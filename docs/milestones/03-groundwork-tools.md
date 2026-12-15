# Milestone 3: groundwork tools

Status: Approved (2026-12-15; amended the same day by the owner: every acceptance criterion is a test or an
owner check, and `cargo xtask accept` runs the GPU ones)

## Goal

The renderer gets the tools every later milestone depends on: a way to draw debug shapes and debug text, a
measured frame time, a profiler, smooth edges, the depth and precision setup a large world needs, and a
verification mode that lets an agent see a frame without a person. The scene from milestone 2 is shown with axes
at the origin, boxes around each object and frame statistics on screen, and a test object 8 km from the origin
renders without jitter.

## Scope

1. **Debug drawing**: an immediate-mode API in `rol-client` (`line`, `aabb`, `axes`, `sphere` as a wireframe),
   collected during the frame and drawn in one draw call with a line-list pipeline, **depth-tested** (lines behind
   objects are hidden). The vertex buffer is reused between frames (no allocation per frame).
2. **Debug text** (D2): our own screen-space text renderer for developer text, using the 8×8 glyphs of the
   `font8x8` crate (basic Latin and the Latin-1 supplement, so accented letters work). One instanced quad per
   character; the glyph bits live in a storage buffer and the fragment shader tests the bit of each pixel. Integer
   scale, positioned in pixels from the top-left corner, drawn last and **not depth-tested**. No textures needed.
   This is developer-only text: plain English literals, no localization keys (CONVENTIONS, section 7).
3. **Frame statistics** on screen with the debug text: frame time (average and worst over the last second), CPU
   time of the frame, GPU time, draw calls and triangles. GPU time is the duration of the **main pass** (scene,
   debug lines and text together), measured with the pass's timestamp writes (`RenderPassTimestampWrites`). The
   owner's Apple M1 Pro supports `TIMESTAMP_QUERY` but not timestamps inside passes or encoders, so pass-level
   timestamps are the method. Results are read back through a ring of 3 buffers with `map_async`, never blocking
   the frame; without the feature the value shows "n/a".
4. **Profiler** (D1): `profiling::scope!` scopes in the frame code. The `rol-client` feature `profile-with-puffin`,
   off by default, turns on `profiling`'s puffin backend and starts a `puffin_http` server on `127.0.0.1:8585`
   (`puffin_http::DEFAULT_PORT`, local machine only) at startup; the owner connects with `puffin_viewer`. Default
   builds contain no profiler and open no port. `cargo xtask check` also lints `rol-client` with that feature on
   this machine, so the feature's code never rots.
5. **Anti-aliasing** (D3): the main pass renders with **4× MSAA** and resolves into the window image. Every pipeline
   in the main pass (mesh, lines, text) and the depth texture use 4 samples.
6. **Reversed-Z**: depth 1 at the near plane and 0 far away, with an infinite far plane; depth cleared to 0 and
   compared with `Greater`.
7. **Camera-relative rendering**: object positions stay in world space and the camera position is subtracted
   before building the matrices sent to the GPU, so the GPU only ever sees small numbers.
8. **Far-origin view**: a test object (a spinning cube) 8 km from the origin. The `F` key toggles the camera target
   between the main scene and that object; in the far view the camera orbits slowly by itself, so jitter would
   be visible without touching the mouse. The orbit camera's distance limits stay as they are.
9. **Verification mode**: `cargo run -p rol-client -- --frames <N> --capture <file.bmp> [--far]` renders N frames,
   writes the last one as a BMP (no dependency; it becomes the base of golden-image tests later) and exits. The
   frame is rendered to an offscreen target when the window surface cannot be copied. This is how an agent
   sees the result without screen-recording permission or mouse input. Frames advance with a **fixed time step**
   (1/60 s per frame, not the clock), so a capture of frame N is the same every run.
10. **Acceptance tests and `cargo xtask accept`**: the scene rendering behind the verification mode is a function
    that renders the scene at a given frame into an offscreen image of a given size, without a window. GPU tests
    named `acceptance_...` in `rol-client` use it and check pixels (see "Tests"); they are `#[ignore]`d so
    `cargo xtask check` (no GPU) skips them. The new command `cargo xtask accept` runs them
    (`cargo test -p rol-client acceptance_ -- --ignored`) and fails if any fails.

## Out of scope

- The game's real text and UI (fonts, layout, windows): milestone 14, once a UI library supports our wgpu.
- GPU timelines inside the profiler: when the profiler integration for our wgpu exists.
- Golden-image tests (first stable renderer milestones: terrain, shadows); this milestone only adds the capture.
- Textures, terrain and any new mesh type (milestones 4 and 5).

## Decisions (answered by the owner on 2026-12-15)

- **D1. Profiler: puffin through `profiling`.** `profiling` 1.0.18 (already in the tree, used inside wgpu) with its
  `profile-with-puffin` feature (`puffin 0.20`), plus `puffin_http 0.17.0` (which requires `puffin 0.20`) as the
  server; the viewer is `puffin_viewer 0.23.0` (also on `puffin 0.20`), installed by the owner with
  `cargo install puffin_viewer --version 0.23.0`, not a project dependency. Shows our scopes **and wgpu's**; CPU
  only; pure Rust. Rejected: Tracy directly (our scopes only) and Tracy through `profiling` (its `tracy-client ^0.18`
  speaks the Tracy 0.14.0 protocol, which Homebrew does not ship). Tracy can be revisited when `profiling` moves to
  a newer `tracy-client`. History: the first answer (Tracy 0.15 through `profiling`) was approved on a version check
  of only one link of the chain and did not work; see CONVENTIONS, section 12.
- **D2. Debug text: our own renderer with `font8x8` 0.3.1** (answered 2026-12-15). The ready-made text libraries
  (`glyphon`, `egui-wgpu`) only support wgpu 30 for now; `font8x8` has no dependencies, MIT license and
  public-domain glyph data (the IBM VGA fonts), and does not depend on wgpu.
- **D3. MSAA: 4 samples** (answered 2026-12-15), supported for our formats on every backend.

## Acceptance criteria

Each criterion is tagged with how it is verified (`docs/milestones/README.md`). The milestone is done when
`cargo xtask check` and `cargo xtask accept` pass and the owner ticked the `[owner]` items.

- XYZ axes at the origin are drawn in red, green and blue. `[accept: acceptance_axes_are_drawn]`
- A wireframe box is drawn around each cube. `[accept: acceptance_boxes_surround_the_cubes]`
- Frame statistics are written in the top-left corner, including a line with accents ("Café naïve").
  `[accept: acceptance_debug_text_is_drawn]` for the pixels; `[check: debug text layout tests]` for the glyphs
  and positions.
- Cube edges are smoothed by MSAA (no stair-stepping on the silhouettes). `[accept: acceptance_msaa_smooths_edges]`
- The far test object renders correctly 8 km from the origin. `[accept: acceptance_far_view_renders_the_far_cube]`
- The half-buried cube is still cut exactly at the ground line (reversed-Z did not break depth testing).
  `[accept: acceptance_depth_cuts_at_the_ground]`
- Camera-relative rendering keeps sub-millimeter precision 8 km from the origin. `[check: camera-relative tests]`
- The profiler feature exists and compiles: `cargo xtask check` also runs clippy on `rol-client` with
  `--features profile-with-puffin` on this machine, so a missing or broken feature fails the check.
  `[check: profiler feature step]`
- `cargo xtask check` passes on macOS, Windows and Linux lints. `[check]`
- In the far view, no vertex jitter while the camera orbits. `[owner]` (judging motion)
- The statistics update while the scene runs, and the GPU time is plausible. `[owner]`
- `cargo run -p rol-client --features profile-with-puffin` and `puffin_viewer` (connecting to `127.0.0.1:8585`)
  show frame scopes from `rol-client` and from wgpu. `[owner]` (an external viewer)

## Tests

`cargo xtask check` (no GPU):

- Debug drawing: an AABB produces 12 edges (24 vertices); axes produce 3 colored lines; clearing the collector
  between frames keeps its capacity (no reallocation).
- Debug text: laying out a string produces one quad per visible character at the expected pixel positions
  (newline and spaces included); accented characters map to their Latin-1 glyphs; an unknown character maps to a
  visible fallback glyph; the glyph buffer has the expected size and bit order.
- Reversed-Z: a point at the near plane maps to depth 1, points farther away map to smaller depth, and depth stays
  above 0 at any finite distance. **The existing test `depth_grows_with_distance_and_stays_in_zero_to_one`
  (`camera.rs`) is replaced** by these, because reversed-Z inverts the depth range by design; this is an intended
  change, not a weakened test.
- Camera-relative rendering: for a point near the camera, the relative path and the absolute path give the same
  clip position within tolerance; with the camera 8 km from the origin, the relative path keeps sub-millimeter
  precision where the absolute path does not.
- Verification mode: the BMP writer produces a valid header and the expected file size for a given resolution;
  the command-line options parse and reject bad values.
- Shaders: the new line and text shaders pass the naga validation test; their uniform layouts match the Rust
  structs. `assert_layout_matches` (`renderer.rs`) is generalized to take the shader source, since today it only
  reads the mesh shader.

`cargo xtask accept` (GPU; each renders the scene offscreen at a fixed frame and size, then checks pixels whose
positions come from projecting known world points with the same camera, so the tests do not depend on exact
images; colors are compared with a tolerance):

- `acceptance_axes_are_drawn`: pixels along each projected axis (away from its ends) are mostly red, green and
  blue respectively.
- `acceptance_boxes_surround_the_cubes`: pixels on the projected edges of each cube's bounding box have the
  debug box color.
- `acceptance_debug_text_is_drawn`: the top-left text area contains text-colored pixels, and the background
  between lines does not.
- `acceptance_msaa_smooths_edges`: across a cube's silhouette, at least one pixel has a color strictly between the
  cube's and the background's (a hard edge would have none).
- `acceptance_far_view_renders_the_far_cube`: with the far view, the pixel where the far cube's center projects
  has the cube's color.
- `acceptance_depth_cuts_at_the_ground`: a point of the half-buried cube just above the ground shows the cube's
  color; a point of it just below the ground shows the ground's color.

## New concepts

Line topology and immediate-mode debug drawing; screen space and orthographic projection; instancing (one quad,
many characters); storage buffers and bit operations in shaders; CPU vs GPU time and timestamp queries; reading
pixels back from the GPU; profiling scopes and Cargo features; multisampling and resolve targets; how depth
precision is distributed and why reversing it helps; floating-point precision and why large coordinates jitter.
