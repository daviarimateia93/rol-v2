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
cargo run -p rol-client  # opens the client
```

You should see a green ground with a spinning red cube, an orange block half buried in the ground and a gray
pillar, lit by a sun.

- Drag with the left button: orbits the camera.
- Scroll (wheel or trackpad): zooms in and out.
- Detailed logs: `RUST_LOG=debug cargo run -p rol-client`.

## Layout

| Path | Role |
|---|---|
| `crates/protocol` | Client/server messages. No network, no rendering, no rules. |
| `crates/client` | Window (`winit`), renderer (`wgpu`), camera and input. WGSL shaders in `crates/client/shaders`. |
| `crates/xtask` | Automation: `cargo xtask check` and the architecture rules between crates. |
| `docs/PLAN.md` | Vision, decisions, architecture, roadmap and open questions. The project's source of truth. |
| `docs/CONVENTIONS.md` | Rules for how to build: architecture, server DDD, determinism, tests, glossary. |
| `docs/DESIGN.md` | Game design (classes, combat, economy, world), filled in over time. |
| `docs/milestones/` | One spec per milestone (scope, acceptance criteria, tests), approved before work starts. |
| `docs/vertex-matrix.html` | Interactive study page: how a matrix transforms a vertex. |
| `docs/history/` | Previous versions of the plan. |
| `CLAUDE.md`, `.claude/` | Instructions for AI agents, their hooks (the check when an agent finishes, the git guard), the `reviewer` agent and the `start-milestone` / `finish-milestone` skills. |
| `.github/` | The pull request template and an on-demand CI workflow (`cargo xtask check` natively on Linux, macOS and Windows). |

Workflow: one task per branch and pull request, each agent in its own worktree (`cargo xtask worktree <branch>`);
agents never commit to `main`; the owner reviews and merges.
See `docs/CONVENTIONS.md`, section 13.

Planned: `rol-world` (map, cells, heights), `rol-sim` (shared rules), `rol-assets` (cooker), `rol-server`
(the game domain, DDD) and `rol-infrastructure` (the server executable).

Dependency rules (checked by `cargo xtask arch`): nothing but the client depends on the renderer, the client
never depends on the server and the server's domain knows no network, database or protocol.

## Roadmap

1. Renderer foundations (milestones 1 to 6, current: 3), ending with a character walking on the terrain
2. Large world: streaming, terrain LOD, sky and fog, cooker, HLOD, shadows (milestones 7 to 11)
3. Minimal MMO: networking, authoritative movement, combat (milestones 12 to 14)
4. Looking like a game: animated character, effects, skills and items, audio (milestones 15 to 18)
5. Content and an MMO world: editor with procedural generation, dungeons, accounts and persistence, ROSE
   systems, second region and operations (milestones 19 to 24)

## Pinned versions

Rust 1.100.1, `wgpu 31`, `winit 0.30`, `glam 0.34`. The wgpu API changes between major versions: check the
official example for the pinned version before copying code from tutorials.
