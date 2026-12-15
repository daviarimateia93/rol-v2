# Milestone 3: groundwork tools

Status: Draft (awaiting the owner's answers to the decisions below)

## Goal

The renderer gets the tools every later milestone depends on: a way to draw debug shapes, a measured frame
time, smooth edges, and the depth and precision setup a large world needs. The scene from milestone 2 is shown
with axes at the origin, boxes around each object and the frame time visible, and an extra test object 8 km
from the origin renders without jitter.

## Scope

1. **Debug drawing**: an immediate-mode API in `rol-client` (`line`, `aabb`, `axes`, `sphere` as a wireframe),
   collected during the frame and drawn in one draw call with a line-list pipeline. The vertex buffer is reused
   between frames (no allocation per frame).
2. **Frame timing**: CPU frame time (average and worst over the last second) and, when the adapter supports
   `TIMESTAMP_QUERY`, GPU time of the main pass. Shown where decision D2 says.
3. **Anti-aliasing (MSAA)**: the main pass renders with multiple samples and resolves into the window image;
   the depth texture gets the same sample count.
4. **Reversed-Z**: depth 1 at the near plane and 0 far away, with an infinite far plane; depth cleared to 0
   and compared with `Greater`.
5. **Camera-relative rendering**: object positions are kept in world space and the camera position is
   subtracted before building the matrices sent to the GPU, so the GPU only ever sees small numbers.
6. **Profiler**: only if decision D1 says so.

## Out of scope

- Text and UI rendering (milestone 14).
- Golden-image tests (first stable renderer milestones: terrain, shadows).
- Any terrain or new mesh type (milestones 4 and 5).

## Decisions needed before starting

- **D1. Profiler.** (a) Tracy: the most complete, shows CPU and GPU timelines in a separate app; needs a
  dependency. (b) puffin: pure Rust, simpler, CPU only; needs a dependency. (c) Postpone until a performance
  problem needs it; the frame timers of item 2 cover this milestone. **Recommendation: (c)**, no dependency now.
- **D2. Where to show the frame time** without text rendering. (a) In the window title, updated twice per
  second, plus a log line; no dependency. (b) Add a text-rendering dependency now. **Recommendation: (a)**.
- **D3. MSAA sample count.** 4 is supported for the formats we use on every backend; more is not guaranteed.
  **Recommendation: 4.**

## Acceptance criteria

- `cargo run -p rol-client` shows: XYZ axes at the origin (red, green, blue), a wireframe box around each
  cube, and the frame time where D2 says, updating while the scene runs.
- Cube edges are visibly smoother than in milestone 2 (MSAA).
- A test object placed 8 km from the origin, with the camera next to it, shows no vertex jitter while the
  camera orbits (camera-relative rendering).
- Depth works as before: the half-buried cube is still cut exactly at the ground line (reversed-Z did not
  break depth testing).
- `cargo xtask check` passes; CI is green on Linux, macOS and Windows.

## Tests

- Debug drawing: an AABB produces 12 edges (24 vertices); axes produce 3 colored lines; clearing the
  collector between frames keeps its capacity (no reallocation).
- Reversed-Z: a point at the near plane maps to depth 1, points farther away map to smaller depth, and depth
  stays above 0 at any finite distance (infinite far plane).
- Camera-relative rendering: for a point near the camera, the relative path and the absolute path give the
  same clip position within tolerance; with the camera 8 km from the origin, the relative path keeps
  sub-millimeter precision where the absolute path does not.
- Shaders: the new line shader passes the naga validation test; its uniform layout matches the Rust struct.

## New concepts

Line topology and immediate-mode debug drawing; CPU vs GPU time and timestamp queries; multisampling and
resolve targets; how depth precision is distributed and why reversing it helps; floating-point precision and
why large coordinates jitter.
