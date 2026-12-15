# Milestone 3: groundwork tools

Status: Approved (2026-12-15)

## Goal

The renderer gets the tools every later milestone depends on: a way to draw debug shapes and debug text, a
measured frame time, a profiler, smooth edges, and the depth and precision setup a large world needs. The scene
from milestone 2 is shown with axes at the origin, boxes around each object and frame statistics written on
screen, and an extra test object 8 km from the origin renders without jitter.

## Scope

1. **Debug drawing**: an immediate-mode API in `rol-client` (`line`, `aabb`, `axes`, `sphere` as a wireframe),
   collected during the frame and drawn in one draw call with a line-list pipeline. The vertex buffer is reused
   between frames (no allocation per frame).
2. **Debug text** (decision D2): our own screen-space text renderer for debugging, using the 8×8 bitmap glyphs
   of the `font8x8` crate (basic Latin and the Latin-1 supplement, so accented letters work). One instanced
   quad per character; the glyph bits live in a storage buffer and the fragment shader tests the bit of each
   pixel. Integer scale (1×, 2×, 3×...), positioned in pixels from the top-left corner. No textures needed.
3. **Frame statistics** on screen with the debug text: frame time (average and worst over the last second),
   CPU time of the frame, GPU time of the main pass (when the adapter supports `TIMESTAMP_QUERY`; otherwise
   "n/a"), draw calls and triangles.
4. **Profiler** (decision D1): `profiling` crate scopes in the frame code (`profiling::scope!`), with Tracy as an
   optional backend behind the `rol-client` feature `profile-with-tracy`, off by default.
5. **Anti-aliasing** (decision D3): the main pass renders with **4× MSAA** and resolves into the window image;
   the depth texture gets the same sample count.
6. **Reversed-Z**: depth 1 at the near plane and 0 far away, with an infinite far plane; depth cleared to 0 and
   compared with `Greater`.
7. **Camera-relative rendering**: object positions stay in world space and the camera position is subtracted
   before building the matrices sent to the GPU, so the GPU only ever sees small numbers.

## Out of scope

- The game's real text and UI (fonts, layout, windows): milestone 14, once a UI library supports our wgpu.
- GPU timelines inside Tracy: when `wgpu-profiler` supports wgpu 31 (today it targets wgpu 30).
- Golden-image tests (first stable renderer milestones: terrain, shadows).
- Textures, terrain and any new mesh type (milestones 4 and 5).

## Decisions (answered by the owner on 2026-12-15)

- **D1. Profiler: Tracy, through the `profiling` crate.** `profiling` is already in the dependency tree (wgpu,
  wgpu-core and wgpu-hal use it), so Tracy shows our code and wgpu's internals on one timeline. Tracy is an
  optional feature, off by default: normal builds and `cargo xtask check` do not compile it (it is C++) and do not open its
  network port. Versions pinned as a matched pair: `tracy-client 0.19.1` with `tracy-client-sys = "=0.31.0"`,
  which speaks the protocol of the **Tracy 0.15.0** viewer (`brew install tracy`), per the version table in
  `tracy-client`'s README.
- **D2. Debug text: our own renderer with `font8x8`.** The ready-made text libraries (`glyphon`, `egui-wgpu`)
  only support wgpu 30 for now. `font8x8` has no dependencies, is MIT-licensed with public-domain glyph data
  (the IBM VGA fonts) and does not depend on wgpu, so it never blocks a wgpu upgrade.
- **D3. MSAA: 4 samples**, the count supported for our formats on every backend.

## Acceptance criteria

- `cargo run -p rol-client` shows: XYZ axes at the origin (red, green, blue), a wireframe box around each
  cube, and the frame statistics in the top-left corner, updating while the scene runs; accented text renders
  correctly (for example a test line "Café naïve: 16.6 ms").
- Cube edges are visibly smoother than in milestone 2 (MSAA).
- A test object placed 8 km from the origin, with the camera next to it, shows no vertex jitter while the
  camera orbits (camera-relative rendering).
- Depth works as before: the half-buried cube is still cut exactly at the ground line (reversed-Z did not break
  depth testing).
- `cargo run -p rol-client --features profile-with-tracy` connects to the Tracy 0.15.0 viewer and shows frame
  zones from `rol-client` and from wgpu. The default build does not include Tracy.
- `cargo xtask check` passes (it lints macOS, Windows and Linux).

## Tests

- Debug drawing: an AABB produces 12 edges (24 vertices); axes produce 3 colored lines; clearing the collector
  between frames keeps its capacity (no reallocation).
- Debug text: laying out a string produces one quad per visible character at the expected pixel positions
  (newline and spaces included); accented characters map to their Latin-1 glyphs; an unknown character maps to
  a visible fallback glyph; the glyph buffer has the expected size and bit order.
- Reversed-Z: a point at the near plane maps to depth 1, points farther away map to smaller depth, and depth
  stays above 0 at any finite distance (infinite far plane).
- Camera-relative rendering: for a point near the camera, the relative path and the absolute path give the same
  clip position within tolerance; with the camera 8 km from the origin, the relative path keeps sub-millimeter
  precision where the absolute path does not.
- Shaders: the new line and text shaders pass the naga validation test; their uniform layouts match the Rust
  structs.

## New concepts

Line topology and immediate-mode debug drawing; screen space and orthographic projection; instancing (one
quad, many characters); storage buffers and bit operations in shaders; CPU vs GPU time and timestamp queries;
profiling zones and Cargo features; multisampling and resolve targets; how depth precision is distributed and
why reversing it helps; floating-point precision and why large coordinates jitter.
