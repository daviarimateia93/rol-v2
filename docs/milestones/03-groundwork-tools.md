# Milestone 3: groundwork tools

Status: Draft (D1 reopened on 2026-12-15: the approved Tracy versions cannot work through the `profiling` crate;
D2 and D3 stand)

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
4. **Profiler** (D1, reopened): `profiling::scope!` scopes in the frame code, with the backend chosen in D1 behind
   an optional `rol-client` feature, off by default. `cargo xtask check` also lints `rol-client` with that feature
   on this machine, so the feature's code never rots.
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
   sees the result without screen-recording permission or mouse input.

## Out of scope

- The game's real text and UI (fonts, layout, windows): milestone 14, once a UI library supports our wgpu.
- GPU timelines inside the profiler: when the profiler integration for our wgpu exists.
- Golden-image tests (first stable renderer milestones: terrain, shadows); this milestone only adds the capture.
- Textures, terrain and any new mesh type (milestones 4 and 5).

## Decisions needed before starting

D1 is open; D2 and D3 are answered.


- **D1. Profiler (reopened, waiting for the owner).** The approved choice (Tracy through `profiling`, with
  `tracy-client 0.19.1` and `tracy-client-sys = "=0.31.0"` for the Tracy 0.15.0 viewer) does not work:
  `profiling` 1.0.18 enables Tracy through `tracy-client ^0.18`, which accepts `tracy-client-sys` only up to 0.29,
  the protocol of the Tracy **0.14.0** viewer, and Homebrew only ships 0.15.0. Options, all checked against the
  crates.io index:
  - (a) **puffin through `profiling`** (`profile-with-puffin`, `puffin 0.20`) plus a `puffin_http 0.17` server in
    the client; the viewer is `puffin_viewer 0.23` (`cargo install puffin_viewer`, not a project dependency). Every
    version lines up on `puffin 0.20`. Shows our scopes **and wgpu's**. CPU only, pure Rust (no C++).
  - (b) **Tracy directly** (`tracy-client 0.19.1` + `tracy-client-sys = "=0.31.0"`, Tracy 0.15.0 from Homebrew).
    The stronger tool, but only our own scopes: wgpu's scopes go through `profiling` and would not show.
  - (c) **Tracy through `profiling`** with `tracy-client 0.18.5` + `tracy-client-sys = "=0.29.0"`: our scopes and
    wgpu's, but the Tracy 0.14.0 viewer must be built from source on macOS.
  - **Recommendation: (a)**; Tracy can be revisited when `profiling` moves to a newer `tracy-client`.
- **D2. Debug text: our own renderer with `font8x8` 0.3.1** (answered 2026-12-15). The ready-made text libraries
  (`glyphon`, `egui-wgpu`) only support wgpu 30 for now; `font8x8` has no dependencies, MIT license and
  public-domain glyph data (the IBM VGA fonts), and does not depend on wgpu.
- **D3. MSAA: 4 samples** (answered 2026-12-15), supported for our formats on every backend.

## Acceptance criteria

Checked by the agent (verification mode, tests):
- A capture of the main scene shows XYZ axes at the origin (red, green, blue), a wireframe box around each cube,
  and the frame statistics in the top-left corner, including a line with accents ("Café naïve").
- A capture shows cube edges smoothed by MSAA (no stair-stepping on the silhouettes).
- A capture with `--far` shows the far test object rendered correctly 8 km from the origin.
- The half-buried cube is still cut exactly at the ground line (reversed-Z did not break depth testing).
- `cargo xtask check` passes (it lints macOS, Windows and Linux, and the profiler feature).

Owner checks (need a person; listed in the pull request, never claimed by the agent):
- In the far view, no vertex jitter while the camera orbits.
- The statistics update while the scene runs, and the GPU time is plausible.
- The profiler viewer chosen in D1 connects and shows frame scopes from `rol-client` (and from wgpu, if the choice
  supports it).

## Tests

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

## New concepts

Line topology and immediate-mode debug drawing; screen space and orthographic projection; instancing (one quad,
many characters); storage buffers and bit operations in shaders; CPU vs GPU time and timestamp queries; reading
pixels back from the GPU; profiling scopes and Cargo features; multisampling and resolve targets; how depth
precision is distributed and why reversing it helps; floating-point precision and why large coordinates jitter.
