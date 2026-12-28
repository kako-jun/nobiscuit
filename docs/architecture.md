# nobiscuit - Architecture

## Project Structure

Raycasting primitives live in the external [termray](https://github.com/kako-jun/termray)
crate. This repo only contains the game-specific code.

```
crates/
└── nobiscuit-cli/           # Game binary
    └── src/
        ├── main.rs          # Game loop (30fps: input → update → render → present)
        ├── terminal.rs      # Half-block ANSI renderer with delta flushing
        ├── input.rs         # Non-blocking crossterm key polling
        ├── maze.rs          # Band-layout house plan (scale per the 2026-12-28 owner ruling, larger than Issue #4) with room roles and region connection graph
        ├── player.rs        # Grid-based movement with animation interpolation
        ├── minimap.rs       # Semi-transparent 2D map overlay
        ├── game.rs          # Game state, World (multi-floor), hunger, pickups, position-driven floor moves
        ├── heights.rs       # NobiscuitHeightMap: staircase slopes for termray's HeightMap
        ├── ui.rs            # HUD (hunger bar, mode indicator, floor indicator, bitmap font messages)
        ├── comic.rs         # Monochrome manga screentone framebuffer post-processor (#46)
        ├── windows.rs       # Open window frames with per-pixel depth compositing
        ├── tiles.rs         # Nobiscuit tile IDs (3..=12 — termray reserves 0..=2)
        ├── nobiscuit_map.rs       # NobiscuitMap: TileMap impl with nobiscuit-aware is_solid
        └── textures.rs      # WallTexturer/FloorTexturer/SpriteArt (fusuma/shoji/tatami)
```

termray supplies: `Camera`, `Framebuffer`, `Color`, `Sprite`, `TileMap` trait, `HeightMap`
trait (+ `FlatHeightMap` for tile-flat worlds), `HitSide`, `HitFace`, `RayHit`, plus the
render skeletons `render_walls`, `render_floor_ceiling`, `project_sprites`, `render_sprites`.
nobiscuit plugs its visuals into those skeletons via the trait implementations in
`textures.rs`, and passes its own `NobiscuitHeightMap` (`heights.rs`): flat everywhere
except staircase runs, where floor and ceiling rise together (#30).

## Tech Stack

- **Rust** (edition 2024, MSRV 1.85.0)
- **termray** — Generic TUI raycasting engine (extracted from the former `nobiscuit-engine`)
- **crossterm** 0.28 — Terminal rendering, raw mode, key input
- **rand** 0.8 — Maze generation, biscuit placement

## Key Concepts

### Framebuffer

Engine は `Color` ピクセルを width x height のバッファに書き込む。
height = ターミナル行数 x 2（ハーフブロック `▀` で垂直解像度が倍）。

```
Terminal: 80 cols x 24 rows
→ Framebuffer: 80 x 48 pixels
→ Half-block: each cell = 2 vertical pixels (fg color + bg color)
```

### DDA Raycasting

1 列に 1 本の ray をグリッド上で飛ばし、壁に当たるまで DDA（Digital Differential Analysis）で走査。

- `RayHit` に距離・面（東西/南北）・タイル座標・`wall_x`（壁面上の水平位置 0.0..1.0）を記録
- Fisheye 補正は `camera.rs` で適用

### Delta Flushing

ターミナルレンダラーはダブルバッファ方式。前フレームと比較し、変更があったセルだけ ANSI エスケープシーケンスを出力。30fps 維持に必須。

### Grid Movement

- 位置はタイル中央（x.5, y.5）に固定
- 向きは 4 方向（東/南/西/北）、90 度ずつ
- 移動・回転はイージング付きアニメーション補間
- アニメーション中は新しい入力を受け付けない

### TileMap Trait

termray は `&dyn TileMap` で動作。nobiscuit は自前の `NobiscuitMap`（迷路生成器の出力）を渡す。
`NobiscuitMap::is_solid` は nobiscuit固有ルールを持つ — EMPTY/STAIRS_UP/STAIRS_DOWN/WINDOW_PASS は歩ける、
WINDOW/SHOJI/DOORS は実体あり。

```rust
pub trait TileMap {
    fn width(&self) -> usize;
    fn height(&self) -> usize;
    fn get(&self, x: i32, y: i32) -> Option<TileType>;
    fn is_solid(&self, x: i32, y: i32) -> bool;
}
```

termray が予約するタイルIDは `0` EMPTY / `1` WALL / `2` VOID の3つのみ。nobiscuit は `3..=12` を自前で定義（`src/tiles.rs`）。

### House Plan Generation

通常階は重複しない1つの帯状レイアウト間取りとして生成する（#38）。島の外接矩形を重ねて彫る方式は使わない。

1. **部屋分割**: 縦軸をピッチ4〜5、横軸をピッチ4〜6のランダムな合成で分割し、内寸 幅3〜5 × 高さ3〜4（廊下帯の脇部屋は高さ2）の部屋の帯を作る（2026-12-28の縮尺判断で #4 原寸より拡大。野比家らしさ優先）。各セルの領域所有者を記録し、床の重複を禁止する。
2. **主廊下の予約**: 中間の帯1本を幅2の廊下とし、横方向はフロアの一部区間だけを覆う（壁から壁への背骨にしない）。面する部屋は両側とも入口を持ち、標準サイズでは各側2室以上が面する。さらに、主廊下に隣り合う部屋帯に第2の廊下区間を予約することがある（#33）: 主廊下とx範囲が4セル以上重なる区間のラン（1〜2セグメント、帯全体は覆わない、開始帯では開始セグメントを部屋のまま残す）を廊下領域にし、廊下領域は `rooms.len()` から連番の複数領域として接続グラフに渡す。小さいマップでは廊下なしの縮小構成にする（生成APIのみのサイズでは、高さ15では帯合成が成立せず廊下なし、高さ7では単帯で部屋の高さが5になるフォールバックがある。spins から到達するゲームサイズでは発生しない）。
3. **部屋役割と塊**: (1,1) を含む部屋=玄関、最大部屋=居間、残りは寝室を割り当てる。役割がドア種と床材（畳／板張り／水回り／石）を決める。床材はセル単位の `FloorKind` としてマップと一緒に保持し、床レンダラへ渡す。役割セットは空間的な塊（#47）として配置する: 居間に隣接する最大の空き部屋を続き間として居間ブロックにし、水回りセット（トイレ・風呂・台所）は隣接した3室の連結 triple のうち総面積最小のものへ（追加セットも同様。triple が残らなければ旧来の面積順の散布に倒し塊は作らない）、寝室＋隣接する最小の空き部屋を寝室ブロック（小部屋は押し入れ）にする。選択は面積＋部屋形状のハッシュ揺らぎで決め、rng を消費しない（下流の生成ピンがずれない）し位置にも寄せない。隣接は内壁の共有長2以上で判定し、継ぎ目越しの隣接は数えない（塊は継ぎ目に依存しない）。生成結果の塊は `BlockReport` として返し、テストが構造オラクルに使う。塊の形成後、塊の外の残り寝室に対して連続（偏り）のパスを適用する（#54/#58）: 台所の単独追加と並び（#54）、トイレ・風呂・居間の並び、ニセのび太の部屋（家具一式のフラグ）の塊・単独付与（#58）。いずれも形状ハッシュの抽選で rng を消費せず、開始部屋・玄関・塊の保証には触れない。#58 の新しいパス（役割ラン・ニセモノの塊・廊下抽選）のチェーン選択は混合キー（splitmix64 で混合した形状ハッシュ）で引く — 素のハッシュの最小値選択にはフロア第九分位への偏りが実測されたため。台所パス（#54）は従来キーのままで、ピンはビット同一に保たれる。主廊下も、帯の区間形状ハッシュの抽選（8%）で帯全体に延びることがある（廊下の連続、#58。内寸20セル以上の全帯スパンに限る）。
4. **接続候補**: 壁1枚の両側にある領域のペアごとに候補を集約。開口の両脇に壁を残す（2セル幅の部屋でも開口できるよう、対角セルは同領域か壁であればよい）。同じペアには1開口だけ置く。
5. **接続グラフ**: 主廊下に面する各室へ入口を確保し、全域木で残りを接続（全域木は常に扉）。残りの領域ペアの約30%をループにし、行き止まり領域への第2開口を優先する。ループのうち居間・寝室系同士は通り抜け窓にでき、入口が窓だけの部屋はできない。開口タイプは両側で一致する（ドア⇔ドア、窓⇔窓のみ）。廊下⇔廊下の辺だけは例外で、ドアでも窓でもなく共有壁を最大2セル開いた通路として直結する（#33）。ジャンクションで孤立柱が残った場合は、接続を保ったままジャンクション側のセルを1つ壁に戻す。異常（#45）はこの段階で差し込む: ドア地帯は全域木の後・ループの前にアンカー領域＋隣接領域の内部辺をすべてドアとして先行選択し（ループは地帯に触れる辺を避け、窓保証も他に候補がない場合に限って地帯に触れる辺を使う）、窓ランは一様ランダムな内壁ライン1本の窓可辺をすべて窓として先行選択する（配置はライン上の候補に限定）。生成結果の異常は `AnomalyReport` として返し、テストが構造オラクルに使う。塊（#47）の内部ペアも同じ段階（全域木の直後、異常より前）にすべてドアとして先行選択し、窓の選択（窓ラン・ループ窓・窓保証）からは除外する。窓ランはライン全体ではなく、候補範囲が9セル以内で連なる適格ペアの「連なり（chain）」として組む: 木のドアや塊ペアなどの割り込みは chain をそこで終わらせるだけで、配置される窓同士の間隔が最大9セルに収まることが構造的に保証される。柱修復は「フロア最後の内壁の部屋間ドア」を撤去しない（保証が選択時だけでなく配置後も成り立つため）。
6. **装飾**: 残った壁には障子だけを、壁ラン単位で連続した1窓として配置する。内壁にガラスの装飾窓は置かない。
7. **階段計画（WorldPlan）**: 階を生成する前に、ワールド全体の帯レイアウトと階境界ごとの階段室を決める。全階が帯の行を共有し、境界 b の階段は帯スロット `b % 2` に入り、上下両階で同一 (x, y, 向き) のフットプリント（踊り場＋段＋踊り場、2行幅）になる。境界ごとに階段はグループとして保持され（#45）、全境界が 4% で2〜4本のクラスタになる（#55 でゴール境界の例外は廃止）: 同じ帯行・同じ向きで横に並び、間隔は「階段幅＋5」以上（間に部屋が入る）、余白はマージンと間隔へランダムに配分する。階段帯の生成はグループ全本を受け取り、各階段の入口側に接する側の隙間にだけ部屋を置く（両隣が階段帯の場合は全隙間）。階段セルは接続グラフの領域に含めず、入口側の開口（下の階は足元側、上の階は頂上側）だけで部屋につなぐ。隣り合う帯が両方とも階段帯の場合は、壁埋め側にも部屋を置いて区画同士を縦に接続する。単一始点の flood fill で到達性を release でも検証し、失敗時は seed を進めて再生成する（未到達セルの壁化はしない）。
8. **全階が通常階（#55）**: ゴール階テンプレートは廃止し、最上階も含め全階を同じ計画生成で作る。特別な部屋は存在しない。生成後にワールド全体の部屋から開始部屋とゴールの部屋を選ぶ: 開始部屋は最上階の寝室ロールから一様ランダム（スポーンはその中心）、ゴールの部屋は開始部屋以外の寝室ロール全体から一様ランダムに選び、そこへガラガラのスプライトを置く。他に寝室が無い小さな世界では、寝室以外の部屋→開始部屋自体、の順にフォールバックする。ガラガラはタイルではなくスプライトで、ミニマップには描かれない（場所は秘密）。開始部屋とゴールの部屋（どちらも寝室の場合）には、のび太の部屋の家具一式（机・押し入れ・緑のカーペット）を強制的に揃える（#58）: 生成側でフラグの立つニセモノと家具の署名が完全に一致し、区別はガラガラだけになる。カーペットは強制対象の部屋の床セルを `FloorKind::Carpet` に塗り替えて実現し、家具は混雑時にビスケットを1つ退けてでも一式を保証する。

### Staircase Heights and Floor Switching (#30)

- `heights.rs` の `NobiscuitHeightMap` が termray の `HeightMap` を実装する。階段セル内では床が足元踊り場の基準高から頂上踊り場の +1 まで線形に上がり、天井も同じだけ上がる（頭上空間は常に1）。下の階では基準 0→1、上の階では −1→0 として同じ物理階段を見るので、頂上踊り場は両階で同じ高さに一致する。
- 階移動はトリガーではなく位置駆動: `World::resolve_move` が移動先を解決し、現在セルか移動先セルが階段フットプリント内で、隣の階の同セルが歩行可能なら、その移動は隣の階で成立する。登り切って引き返す・途中で引き返すは同じ仕組みで対称に動く。テレポート着地（first-match）や空きセルへのフォールバック着地は存在しない。
- プレイヤーの視点高さはグリッドスライドアニメーション中に `floor_height_at` でサンプリングし、勾配に追随させる。描画は現在階の HeightMap を床・天井・壁・スプライト投影すべてに渡す。
- ドアの開状態は `(floor, x, y)` で保持する（従来の (x, y) のみだと別階の同座標ドアと状態が混ざる潜在バグがあった）。
- 生成の失敗はプラン単位で扱う: 1フロアが100回試行しても連結しない場合はそのプラン全体の失敗として `World::new` が捕捉し、進んだ乱数ストリームから新しいプラン（帯・階段位置ごと）を引き直す（最大8プラン）。

通り抜け窓は衝突・通常rayでは非solid。`windows.rs` が共有壁の中央面にある窓枠を列ごとに追跡し、奥行きを持つ画素として合成する。複数の窓枠・壁・spriteの前後関係を保ち、開口の中央からは隣室が見える。装飾窓は従来通りsolidである。

### Torus Floors (#44)

- **生成**: `connect_regions` は境界リングの2ラインをトーラス隣接として扱う。反対側の端に触れる領域ペアには継ぎ目候補（両リングセルに同じタイルを書く対開口）が付くが、内側に候補がある辺では常に内側の開口が優先され、継ぎ目だけの辺は全域木の最後尾に回る（どの領域も継ぎ目に依存しない）。各軸に最低1つの横断を強制配置する。柱修理は継ぎ目対を原子的に移動・除去し、柱判定自体も modulo で行う。到達性検証の flood fill は包み込む。障子装飾はリングラインにも付け、外周だけが素の壁にならないようにする。階段シャフトは継ぎ目に触れない（x ≥ 5、帯 y ≥ 5）。
- **移動**: `Floor.torus`（生成フロアは全て true）が包み込みの有無を決める。`World::resolve_move` は発生元・移動先を modulo 化する。`Player` は継ぎ目ステップを隣のコピーのセル中心へアニメーションし、歩行完了時にカメラ位置を正規化する。モダンの衝突判定は `WrapView`（modulo 参照する `TileMap` アダプタ）経由で行う。ドアの開閉・ビスケット取得・訪問済み記録もトーラス距離／近傍で処理する。
- **描画**: 通常階は `TorusView`（実マップを copies × copies にタイル化した `TileMap`。コピー数は描画深度20を中心コピーから覆う分だけ）＋中心コピーへずらしたカメラで描く。レイは継ぎ目を越えて進み、スプライトは全コピーに複製してから投影する（継ぎ目の向こうのビスケットが見え、近づけば取得できる）。`NobiscuitHeightMap` と床材ルックアップはセル座標を modulo 化する（床パターン関数自体は生座標のままなのでパターンは連続する）。窓の光もタイル化ビュー経由で継ぎ目を越える。ミニマップはリングセルを描き、マーカーを反対端へ折り返す。
- **既知の小さな不整合**: 壁の per-tile ハッシュ（色味の揺らぎ・縦溝）は termray がヒット座標から計算するため、継ぎ目を越えたコピーでは同じ壁タイルでも色味が ±1.5/255 程度ずれる／縦溝の有無が切り替わることがある。形状・接続・当たり判定には影響しない。

### Sprite System

1. `project_sprites`: ワールド座標 → スクリーン座標に投影。FOV カリング、距離ソート
2. `render_sprites`: AA パターンをスクリーン上にスケーリング描画。壁との深度テスト付き
3. パターン文字: `#` = 不透明、`+` = 影/ハイライト、`.` = 透明

### Alpha Blending

`Framebuffer::blend_pixel` で既存ピクセルと新しい色をアルファブレンド。ミニマップの半透明オーバーレイに使用。

## Data Flow

```
Input (crossterm)
  → Player (grid move / turn)
    → Camera (position + angle)
      → Ray casting (DDA per column)
        → Floor/Ceiling renderer (perspective-correct world coords)
        → Wall renderer (procedural texture)
        → Sprite renderer (AA art + depth test)
        → Open window frame pass (per-pixel depth vs walls/sprites/other frames)
          → Minimap overlay (alpha blend)
            → HUD (hunger bar, messages)
              → Terminal renderer (delta flush)
                → ANSI half-block output
```

## Performance

- **ターゲット**: 30fps
- **フレーム時間**: 33ms
- **最大描画深度**: 20.0 world units
- **ボトルネック**: 床・天井のピクセルごとの座標計算（列×行のループ）
- **最適化**: デルタフラッシュで ANSI 出力を最小化
