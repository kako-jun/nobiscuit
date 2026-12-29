mod comic;
mod game;
mod heights;
mod input;
mod maze;
mod minimap;
mod nobiscuit_map;
mod player;
mod terminal;
mod textures;
mod tiles;
mod ui;
mod windows;

use rand::{SeedableRng, rngs::StdRng};
use std::time::{Duration, Instant};

use termray::{Color, Framebuffer, TileMap, render_floor_ceiling, render_walls};

use crate::comic::DisplayMode;
use crate::game::{EndingPhase, FADE_DURATION, GamePhase, GameState, World};
use crate::input::{GameInput, poll_input};
use crate::player::{Player, PlayerMode};
use crate::terminal::TerminalRenderer;
use crate::textures::NobiscuitTextures;

const MAX_DEPTH: f64 = 20.0;
const TARGET_FPS: u64 = 30;
const FRAME_DURATION: Duration = Duration::from_millis(1000 / TARGET_FPS);

/// Take one grid step, forward or backward. The world resolves the step;
/// when it crosses a staircase to the adjacent floor, the current floor
/// switches at the moment the step begins, so the slide animation, the
/// position and the facing all stay continuous (Issue #30).
fn try_step(world: &mut World, player: &mut Player, backward: bool) {
    let (gx, gy) = player.grid_pos();
    let (dx, dy) = if backward {
        player.backward_delta()
    } else {
        player.forward_delta()
    };
    if let Some((floor, nx, ny)) = world.resolve_move(gx, gy, dx, dy) {
        world.current_floor = floor;
        player.start_move(nx, ny);
    }
}

/// One frame of modern-mode free movement (Issue #12). The world owns
/// the move, so a staircase exit blocked as a wall on this floor is
/// retried through `resolve_move` on the adjacent floor — the same
/// rule a classic step uses (Issue #30).
fn try_free_move(world: &mut World, player: &mut Player, backward: bool, dt: f64) {
    let (dx, dy) = player.free_displacement(backward, dt);
    world.free_move_axis(player, dx, 0.0);
    world.free_move_axis(player, 0.0, dy);
}

fn main() {
    let mut term = TerminalRenderer::new();
    let (cols, rows) = term.size();
    let fb_width = cols;
    let fb_height = rows * 2;

    let mut fb = Framebuffer::new(fb_width, fb_height);

    let mut rng = std::env::var("NOBISCUIT_SEED")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .map(StdRng::seed_from_u64)
        .unwrap_or_else(StdRng::from_entropy);

    // Start with a dummy world; the real one is created after galagara
    let mut world = World::new(1, 15, 13, &mut StdRng::seed_from_u64(0));
    let (start_x, start_y) = world.start_position();
    let mut player = Player::new(start_x, start_y);
    let mut state = GameState::new();
    state.phase = GamePhase::GaragaraStart {
        spins: 0,
        shake_timer: 0.0,
    };

    // Reproducible direct entry for visual checks; unset keeps the opening.
    if let Some(spins) = std::env::var("NOBISCUIT_SPINS")
        .ok()
        .and_then(|value| value.parse::<u32>().ok())
        .filter(|&spins| spins > 0)
    {
        let params = game::maze_params_from_spins(spins);
        world = World::new(params.num_floors, params.width, params.height, &mut rng);
        let (start_x, start_y) = world.start_position();
        player = Player::new(start_x, start_y);
        state = GameState::new();
        state.init_visited(&world);
        state.phase = GamePhase::Playing;
    }

    let mut last_frame = Instant::now();
    // Display mode (Issue #46): colour by default, `T` toggles the
    // black & white screentone post-process. Kept in main (not in
    // GameState) so it survives retries within a session.
    let mut display_mode = DisplayMode::Color;
    // Reused across frames: the tiled sprite copies for torus-floor
    // rendering (Issue #44), so the per-frame render does not allocate
    // a fresh Vec of every copy.
    let mut sprite_copies: Vec<termray::Sprite> = Vec::new();

    loop {
        let now = Instant::now();
        let dt = now.duration_since(last_frame).as_secs_f64().min(0.1); // cap at 100ms
        last_frame = now;

        // Input
        let input = poll_input(Duration::from_millis(5));

        match state.phase {
            GamePhase::GaragaraStart {
                ref mut spins,
                ref mut shake_timer,
            } => {
                // Decrease shake timer
                *shake_timer = (*shake_timer - dt).max(0.0);

                match &input {
                    Some(GameInput::Quit) => break,
                    Some(GameInput::Confirm) if *spins > 0 => {
                        // Confirm: generate the real world from spin count
                        let params = game::maze_params_from_spins(*spins);
                        world =
                            World::new(params.num_floors, params.width, params.height, &mut rng);
                        let (start_x, start_y) = world.start_position();
                        player = Player::new(start_x, start_y);
                        state = GameState::new();
                        state.init_visited(&world);
                        state.phase = GamePhase::Playing;
                        continue;
                    }
                    Some(GameInput::Confirm) => {
                        // spins == 0: treat Enter/Space as a spin too
                        *spins += 1;
                        *shake_timer = 0.3;
                    }
                    Some(
                        GameInput::MoveForward
                        | GameInput::MoveBackward
                        | GameInput::TurnLeft
                        | GameInput::TurnRight
                        | GameInput::ToggleMinimap
                        | GameInput::ToggleControlMode
                        | GameInput::ToggleDisplayMode
                        | GameInput::Retry
                        | GameInput::Decline
                        | GameInput::AnyKey,
                    ) => {
                        *spins += 1;
                        *shake_timer = 0.3;
                    }
                    _ => {}
                }
            }
            GamePhase::Playing => {
                if state.is_alive && !state.cleared {
                    // Handle quit and toggles during normal play
                    match &input {
                        Some(GameInput::Quit) => break,
                        Some(GameInput::ToggleMinimap) => {
                            state.activate_minimap();
                        }
                        Some(GameInput::ToggleControlMode) => {
                            let next = match player.mode() {
                                PlayerMode::Classic => PlayerMode::Modern,
                                PlayerMode::Modern => PlayerMode::Classic,
                            };
                            player.set_mode(next);
                            let label = match next {
                                PlayerMode::Classic => "CLASSIC",
                                PlayerMode::Modern => "MODERN",
                            };
                            state.message = Some((label.to_string(), 1.5));
                        }
                        Some(GameInput::ToggleDisplayMode) => {
                            display_mode = match display_mode {
                                DisplayMode::Color => DisplayMode::Comic,
                                DisplayMode::Comic => DisplayMode::Color,
                            };
                            let label = match display_mode {
                                DisplayMode::Color => "COLOR",
                                DisplayMode::Comic => "COMIC",
                            };
                            state.message = Some((label.to_string(), 1.5));
                        }
                        _ => {}
                    }

                    // Modern mode (Issue #12) moves continuously every
                    // frame; the world still owns floor switching. It is
                    // handled BEFORE `advance` so the eye height settled
                    // below already reflects this frame's position (and
                    // this frame's floor, after a staircase crossing) —
                    // otherwise camera.z would lag one frame behind.
                    if player.mode() == PlayerMode::Modern {
                        match &input {
                            Some(GameInput::TurnLeft) => player.free_turn(true, dt),
                            Some(GameInput::TurnRight) => player.free_turn(false, dt),
                            Some(GameInput::MoveForward) => {
                                try_free_move(&mut world, &mut player, false, dt)
                            }
                            Some(GameInput::MoveBackward) => {
                                try_free_move(&mut world, &mut player, true, dt)
                            }
                            _ => {}
                        }
                    }

                    // Tell the player whether the current floor wraps
                    // (Issue #44) before advancing: seam crossings
                    // animate into the adjacent copy and the position
                    // canonicalises once the step completes.
                    player.wrap_dims = world.torus_dims();

                    // Advance the player animation; the eye height follows
                    // the floor (flat rooms, staircase slopes) underneath.
                    let heights = world.current_height_map();
                    player.advance(dt, &heights);

                    // Start a new step/turn when idle. Steps are resolved
                    // by the world, which may carry the player through a
                    // staircase onto the adjacent floor (Issue #30).
                    if player.mode() == PlayerMode::Classic && player.is_idle() {
                        match &input {
                            Some(GameInput::TurnLeft) => player.start_turn(true),
                            Some(GameInput::TurnRight) => player.start_turn(false),
                            Some(GameInput::MoveForward) => {
                                try_step(&mut world, &mut player, false)
                            }
                            Some(GameInput::MoveBackward) => {
                                try_step(&mut world, &mut player, true)
                            }
                            _ => {}
                        }
                    }

                    // Update fog of war. Mid-crossing the camera can
                    // sit a fraction past the edge (adjacent copy), so
                    // on a torus floor the visited cell is the wrapped
                    // one, not the clamped one (Issue #44).
                    let map_w = world.current_map().width();
                    let map_h = world.current_map().height();
                    let (vis_x, vis_y) = match world.torus_dims() {
                        Some((mw, mh)) => (
                            player.camera.x.rem_euclid(mw as f64) as usize,
                            player.camera.y.rem_euclid(mh as f64) as usize,
                        ),
                        None => (
                            player.camera.x.max(0.0) as usize,
                            player.camera.y.max(0.0) as usize,
                        ),
                    };
                    state.update_visited(
                        world.current_floor,
                        vis_x,
                        vis_y,
                        map_w,
                        map_h,
                        world.torus_dims().is_some(),
                    );

                    // Update game state (hunger, pickups, doors)
                    state.update(&mut world, player.camera.x, player.camera.y, dt);
                } else {
                    // Dead or cleared: advance ending phases
                    match state.ending_phase {
                        EndingPhase::FadeOut(timer) => {
                            let new_timer = timer - dt;
                            if new_timer <= 0.0 {
                                state.ending_phase = EndingPhase::Result(0.0);
                            } else {
                                state.ending_phase = EndingPhase::FadeOut(new_timer);
                            }
                            // Ignore all input during fade
                        }
                        EndingPhase::Result(timer) => {
                            state.ending_phase = EndingPhase::Result(timer + dt);
                            match &input {
                                Some(GameInput::Retry) => {
                                    // Restart: go back to galagara
                                    world = World::new(1, 15, 13, &mut StdRng::seed_from_u64(0));
                                    let (start_x, start_y) = world.start_position();
                                    player = Player::new(start_x, start_y);
                                    state = GameState::new();
                                    state.phase = GamePhase::GaragaraStart {
                                        spins: 0,
                                        shake_timer: 0.0,
                                    };
                                    continue;
                                }
                                Some(GameInput::Quit) | Some(GameInput::Decline) => break,
                                _ => {}
                            }
                        }
                        EndingPhase::None => {
                            // Shouldn't happen, but handle gracefully
                            if input.is_some() {
                                break;
                            }
                        }
                    }
                }
            }
        }

        // Check terminal resize
        term.resize();
        let (cols, rows) = term.size();
        let new_w = cols;
        let new_h = rows * 2;
        if fb.width() != new_w || fb.height() != new_h {
            fb = Framebuffer::new(new_w, new_h);
        }

        // Render
        fb.clear(Color::default());

        match state.phase {
            GamePhase::GaragaraStart { spins, shake_timer } => {
                ui::render_garagara_screen(&mut fb, spins, shake_timer);
            }
            GamePhase::Playing => {
                match state.ending_phase {
                    EndingPhase::Result(timer) => {
                        // Black screen with result text
                        if !state.is_alive {
                            ui::render_game_over_screen(&mut fb, timer);
                        } else {
                            ui::render_clear_screen(
                                &mut fb,
                                timer,
                                state.biscuits_eaten,
                                state.elapsed_time,
                                state.floors_visited.len(),
                            );
                        }
                    }
                    _ => {
                        // Normal 3D rendering (also used during FadeOut)
                        let current_map = world.current_map();
                        let heights = world.current_height_map();
                        let num_rays = fb.width();
                        // Torus floors (Issue #44) render through the
                        // tiled TorusView with the camera shifted into
                        // the centre copy, so walls, floor, sprites and
                        // window light all continue across the seam.
                        // Non-wrapping floors keep the plain path below.
                        let torus_view = world
                            .torus_dims()
                            .map(|_| crate::nobiscuit_map::TorusView::new(current_map, MAX_DEPTH));
                        let mut render_camera = termray::Camera::with_z(
                            player.camera.x,
                            player.camera.y,
                            player.camera.z,
                            player.camera.angle,
                            player.camera.fov,
                        );
                        render_camera.set_pitch(player.camera.pitch);
                        sprite_copies.clear();
                        let (render_map, sprite_slice): (&dyn TileMap, &[termray::Sprite]) =
                            match &torus_view {
                                Some(view) => {
                                    let (ox, oy) = view.origin();
                                    render_camera.x += ox as f64;
                                    render_camera.y += oy as f64;
                                    let (cx, cy) = view.copies();
                                    let (mw, mh) =
                                        (current_map.width() as f64, current_map.height() as f64);
                                    for b in 0..cy {
                                        for a in 0..cx {
                                            for s in world.current_sprites() {
                                                sprite_copies.push(termray::Sprite {
                                                    x: s.x + a as f64 * mw,
                                                    y: s.y + b as f64 * mh,
                                                    sprite_type: s.sprite_type,
                                                });
                                            }
                                        }
                                    }
                                    (view as &dyn TileMap, sprite_copies.as_slice())
                                }
                                None => (current_map as &dyn TileMap, world.current_sprites()),
                            };
                        let rays = render_camera.cast_all_rays(render_map, num_rays, MAX_DEPTH);

                        let tex = NobiscuitTextures::with_floor_kinds(
                            world.current_floor_kinds(),
                            current_map.width(),
                            if torus_view.is_some() {
                                current_map.height()
                            } else {
                                0
                            },
                        );

                        // Floor and ceiling (staircase slopes included)
                        render_floor_ceiling(
                            &mut fb,
                            &rays,
                            &tex,
                            &heights,
                            &render_camera,
                            MAX_DEPTH,
                        );

                        // Walls
                        render_walls(&mut fb, &rays, &tex, &heights, &render_camera, MAX_DEPTH);

                        // Sprites (biscuits + garagara + furniture)
                        let projected = termray::project_sprites(
                            sprite_slice,
                            &render_camera,
                            &heights,
                            fb.width(),
                            fb.height(),
                        );
                        termray::render_sprites(&mut fb, &projected, &rays, &tex, MAX_DEPTH);
                        windows::render_windows(
                            &mut fb,
                            render_map,
                            &render_camera,
                            &rays,
                            &projected,
                            MAX_DEPTH,
                        );

                        // Minimap overlay
                        if state.show_minimap {
                            let visited_floor = if state.debug_mode {
                                &[] as &[Vec<bool>]
                            } else {
                                state
                                    .visited
                                    .get(world.current_floor)
                                    .map(|v| v.as_slice())
                                    .unwrap_or(&[])
                            };
                            let reveal_all = state.debug_mode || state.minimap_reveal_all;
                            minimap::render_minimap(
                                &mut fb,
                                current_map,
                                player.camera.x,
                                player.camera.y,
                                player.camera.angle,
                                visited_floor,
                                reveal_all,
                                torus_view.is_some(),
                                display_mode == DisplayMode::Comic,
                            );
                        }

                        // HUD: hunger bar (always visible) + floor indicator (only with minimap)
                        ui::render_hunger_bar(&mut fb, state.hunger);
                        if state.show_minimap {
                            ui::render_floor_indicator(
                                &mut fb,
                                world.current_floor + 1,
                                world.floors.len(),
                            );
                        }

                        // Message display
                        if let Some((ref text, _)) = state.message {
                            let msg_color = if state.is_alive {
                                Color::rgb(255, 255, 200)
                            } else {
                                Color::rgb(255, 80, 80)
                            };
                            ui::render_message(&mut fb, text, msg_color);
                        }

                        // FadeOut effects
                        if let EndingPhase::FadeOut(timer) = state.ending_phase {
                            let factor = (timer / FADE_DURATION).clamp(0.0, 1.0);
                            fb.darken_all(factor);

                            // Starvation: shift frame down for collapse effect
                            if !state.is_alive {
                                let progress =
                                    ((FADE_DURATION - timer) / FADE_DURATION).clamp(0.0, 1.0);
                                let shift = (progress * fb.height() as f64 * 0.3) as usize;
                                fb.shift_down(shift);
                            }
                        }
                    }
                }
            }
        }

        // Comic mode (Issue #46): tone the finished frame — 3D view,
        // minimap and HUD alike — as the very last step before
        // presenting, so every screen drawn above is covered.
        if display_mode == DisplayMode::Comic {
            comic::apply_comic(&mut fb);
        }

        // Present to terminal
        term.present(&fb);

        // Frame timing
        let elapsed = last_frame.elapsed();
        if elapsed < FRAME_DURATION {
            std::thread::sleep(FRAME_DURATION - elapsed);
        }
    }

    term.cleanup();
}
