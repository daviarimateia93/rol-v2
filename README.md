# rol-v2

An MMORPG with ROSE Online's gameplay in a world like Breath of the Wild's, written in Rust on top of `wgpu`,
on a home-grown foundation (no off-the-shelf engine). Solo development, learning while building.

Pillars:
- **a large, continuous world** with the horizon visible; dungeons and interiors are standalone maps with a
  loading screen;
- **efficient LOD** in the spirit of Unreal: streamed cells, LOD generated offline, HLOD, GPU culling;
- **ROSE-style gameplay** with an authoritative server: click to walk, chase camera, skills, items.

Current status: milestone 2 of 24 done (mesh with camera, depth and lighting). Full plan, decisions and status
in [`docs/PLAN.md`](docs/PLAN.md).

## Running

Platforms: macOS, Windows and Linux. Requirements: `rustup` (it installs the Rust version pinned in
`rust-toolchain.toml` by itself) and a GPU with Metal, DX12 or Vulkan.

```bash
git clone git@github.com:daviarimateia93/rol-v2.git
cd rol-v2
cargo xtask check        # formatting, clippy for macOS/Windows/Linux, tests and architecture rules (the gate)
cargo xtask accept       # GPU acceptance tests: render offscreen and check pixels (needs a GPU)
cargo run -p rol-client  # opens the client
```

You should see a green ground with a spinning red cube, an orange block half buried in the ground and a gray
pillar, lit by a sun, with debug shapes (XYZ axes at the origin, a yellow box around each cube) and frame
statistics in the top-left corner.

- Drag with the left button: orbits the camera.
- Scroll (wheel or trackpad): zooms in and out.
- `F`: switches to the far view, a spinning cube 8 km from the origin, circled by the camera on its own (and back).
- Detailed logs: `RUST_LOG=debug cargo run -p rol-client`.
- Verification mode, no window: `cargo run -p rol-client -- --frames 60 --capture frame.bmp [--far]` renders 60
  frames (1/60 s each), writes the last one to `frame.bmp` and exits.
- Profiler: `cargo run -p rol-client --features profile-with-puffin`, then `puffin_viewer` (installed once with
  `cargo install puffin_viewer --version 0.23.0`); it connects to `127.0.0.1:8585`.

## Layout

| Path | Role |
|---|---|
| `crates/protocol` | Client/server messages. No network, no rendering, no rules. |
| `crates/client` | The game client, in layers: `render` (the GPU, `wgpu`), `debug` (debug lines, text, statistics), `scene` (what is shown, cameras), `app` (window with `winit`, frame loop, verification mode). WGSL shaders in `crates/client/shaders`. |
| `crates/xtask` | Automation: `cargo xtask check`, `cargo xtask accept`, the architecture rules (between crates, and between the layers of the client's modules) and the milestone spec rules. |
| `docs/PLAN.md` | Vision, decisions, architecture, roadmap and open questions. The project's source of truth. |
| `docs/CONVENTIONS.md` | Rules for how to build: architecture, server DDD, determinism, tests, glossary. |
| `docs/DESIGN.md` | Game design (classes, combat, economy, world), filled in over time. |
| `docs/milestones/` | One spec per milestone, approved by the owner on the milestone branch before implementation. |
| `docs/vertex-matrix.html` | Interactive study page: how a matrix transforms a vertex. |
| `docs/history/` | Previous versions of the plan. |
| `CLAUDE.md`, `.claude/` | Instructions for AI agents, their hook (the check when an agent finishes), the `reviewer`, `planner` and `game-architect` agents and the `draft-spec` / `start-milestone` / `finish-milestone` skills. |
| `.github/` | The pull request template and an on-demand CI workflow (`cargo xtask check` natively on Linux, macOS and Windows). |

Each milestone uses one chat, one branch, one worktree and one pull request from spec through implementation.
Commits stay local through acceptance and review by default, with one push at the end. The owner reviews
and merges. See `docs/CONVENTIONS.md`, sections 13 and 13a.

Planned: `rol-world` (map, cells, heights), `rol-sim` (shared rules), `rol-assets` (cooker), `rol-server`
(the game domain, DDD) and `rol-infrastructure` (the server executable).

Dependency rules (checked by `cargo xtask arch`): nothing but the client depends on the renderer, the client
never depends on the server and the server's domain knows no network, database or protocol. Inside the client,
each layer of modules uses only the layers below it: `render` < `debug` < `scene` < `app`
(`docs/CONVENTIONS.md`, section 7.1).

## Roadmap

1. Renderer foundations (milestones 1 to 6, current: 3), ending with a character walking on the terrain
2. Large world: streaming, terrain LOD, sky and fog, cooker, HLOD, shadows (milestones 7 to 12)
3. Minimal MMO: networking, authoritative movement, combat (milestones 13 to 15)
4. Looking like a game: animated character, effects, skills and items, combat attributes and formulas, equipment,
   progression, passive and active skills, ranged combat, consumables, equipment degree, audio (milestones 16 to 27)
5. Content and an MMO world: editor with procedural generation, dungeons, accounts and persistence, ROSE
   systems, second region and operations (milestones 28 to 33)

## Pinned versions

Rust 1.100.1, `wgpu 31`, `winit 0.30`, `glam 0.34`. The wgpu API changes between major versions: check the
official example for the pinned version before copying code from tutorials.
