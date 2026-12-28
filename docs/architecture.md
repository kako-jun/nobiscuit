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
        ├── game.rs          # Game state, World (multi-floor), hunger, pickups, stairs
        ├── ui.rs            # HUD (hunger bar, floor indicator, bitmap font messages)
        ├── windows.rs       # Open window frames with per-pixel depth compositing
        ├── tiles.rs         # Nobiscuit tile IDs (3..=12 — termray reserves 0..=2)
        ├── nobiscuit_map.rs       # NobiscuitMap: TileMap impl with nobiscuit-aware is_solid
        └── textures.rs      # WallTexturer/FloorTexturer/SpriteArt (fusuma/shoji/tatami)
```

termray supplies: `Camera`, `Framebuffer`, `Color`, `Sprite`, `TileMap` trait, `HeightMap`
trait (+ `FlatHeightMap` for tile-flat worlds), `HitSide`, `HitFace`, `RayHit`, plus the
render skeletons `render_walls`, `render_floor_ceiling`, `project_sprites`, `render_sprites`.
nobiscuit plugs its visuals into those skeletons via the trait implementations in
`textures.rs`, and passes `&FlatHeightMap` to keep its floors / ceilings flat.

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
`NobiscuitMap::is_solid` は nobiscuit固有ルールを持つ — EMPTY/GOAL/STAIRS_UP/STAIRS_DOWN/WINDOW_PASS は歩ける、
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
2. **主廊下の予約**: 中間の帯1本を幅2の廊下とし、横方向はフロアの一部区間だけを覆う（壁から壁への背骨にしない）。面する部屋は両側とも入口を持ち、標準サイズでは各側2室以上が面する。小さいマップでは廊下なしの縮小構成にする（生成APIのみのサイズでは、高さ15では帯合成が成立せず廊下なし、高さ7では単帯で部屋の高さが5になるフォールバックがある。spins から到達するゲームサイズでは発生しない）。
3. **部屋役割**: 開始部屋=玄関、最大部屋=居間、最小部屋群=トイレ・風呂・台所、残りは寝室を割り当てる。役割がドア種と床材（畳／板張り／水回り／石）を決める。床材はセル単位の `FloorKind` としてマップと一緒に保持し、床レンダラへ渡す。
4. **接続候補**: 壁1枚の両側にある領域のペアごとに候補を集約。開口の両脇に壁を残す（2セル幅の部屋でも開口できるよう、対角セルは同領域か壁であればよい）。同じペアには1開口だけ置く。
5. **接続グラフ**: 主廊下に面する各室へ入口を確保し、全域木で残りを接続（全域木は常に扉）。残りの領域ペアの約30%をループにし、行き止まり領域への第2開口を優先する。ループのうち居間・寝室系同士は通り抜け窓にでき、入口が窓だけの部屋はできない。開口タイプは両側で一致する（ドア⇔ドア、窓⇔窓のみ）。
6. **装飾**: 残った壁には障子だけを、壁ラン単位で連続した1窓として配置する。内壁にガラスの装飾窓は置かない。
7. **階段と検証**: 通常階では廊下を優先して上り・下りを各1つ（必要な方向のみ）配置し、廊下に候補が足りない場合は空きセル全般から選ぶ。単一始点の flood fill で到達性を release でも検証し、失敗時は seed を進めて再生成する（未到達セルの壁化はしない）。
8. **ゴール階**: 最上階は固定テンプレート（下り階段→縦廊下→ふすま→のび太の部屋）。周囲VOIDと歩行空間の境界は壁で封止する。

通り抜け窓は衝突・通常rayでは非solid。`windows.rs` が共有壁の中央面にある窓枠を列ごとに追跡し、奥行きを持つ画素として合成する。複数の窓枠・壁・spriteの前後関係を保ち、開口の中央からは隣室が見える。装飾窓は従来通りsolidである。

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
