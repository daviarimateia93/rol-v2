# Milestone 6: walking on the terrain

Status: Done (2026-12-21, PR #14)

## Goal

The first playable version, alone and without a network: a **character** (a capsule standing in for it) stands on
the cell of terrain, the owner clicks on the ground and it walks there in a straight line, following the hills and
stopping where the ground is too steep, while a ROSE-style **chase camera** follows it, turned by dragging the
mouse and zoomed with the wheel, and never goes into the ground: when a hill comes between the camera and the
character, the camera moves closer. The walking rules live in the new **`rol-sim`** crate, advanced in fixed
**ticks** of the simulation (20 per second, the server's rate) and drawn at the screen's rate by interpolating
between the last two ticks: the same rules the server will run in milestone 12 and the client will predict with in
milestone 13.

## Scope

Where the code goes (CONVENTIONS 4 and 7.1): the movement rules in the new crate **`rol-sim`** (deterministic,
no IO, depending on `rol-world`); a query for the slope of the drawn triangle in **`rol-world`**; in `rol-client`,
the chase camera in `scene::camera`, the character's presentation (interpolation, its capsule and debug shapes) in
a new `scene::character`, the capsule's mesh data and mesh ids in `render`, and the fixed-step loop, the click and
the scripted walk of captures in `app` (`app::session`, `app::window`, `app::cli`, `app::capture`). This spec is
written against milestone 5 as built (pull request #12): `rol_world::Heightmap` with `height`, `normal` and
`raycast`, `render::Viewpoint::ray_through_pixel`, `scene::camera::OrbitCamera` and `Cameras`, the mouse marker
in `app::session`.

1. **The `rol-sim` crate**: a new workspace member with `[lints] workspace = true`, already guarded by
   `cargo xtask arch` (its rule in `crates/xtask/src/architecture.rs` exists and starts applying with the crate).
   It depends on `rol-world` and on `glam` for vectors (already the project's math crate, PLAN 2, used by
   `rol-world`): not a new dependency of the project, but a new edge, so the pull request amends its row of
   CONVENTIONS 4 ("may depend on: `rol-world`") in the same commit (CONVENTIONS 15), as milestone 5 did for
   `rol-world`. Style "functional core" (CONVENTIONS 4): plain data and pure functions, no IO, threads, clock or
   global state; every rule follows CONVENTIONS 6 (fixed step, deterministic, a mandatory determinism test). Its
   rule in `architecture.rs` also forbids `png`, as `rol-world`'s does, since the server depends on both (raised by
   the expert review; one line, and the matching words in CONVENTIONS 4). A comment in the crate states its
   floating-point practice (raised by the expert review): glam's scalar types only (`Vec2`, `Vec3`, not the SIMD
   `Vec3A` or `Vec4`) and only `+`, `-`, `*`, `/` and `sqrt`, which are correctly rounded, so the client and the
   server agree in practice; CONVENTIONS 6 still promises nothing across platforms.
2. **The tick** (PLAN 1 and 3: the server simulates at 20 ticks per second; CONVENTIONS 7.1, rule 3): `rol-sim`
   defines the length of a tick, 50 ms, as a constant and as a `Duration` (time in the rules is the tick, never the
   system clock; CONVENTIONS 5.8 and 6), and a tick counter. The client predicts with the server's step (milestone
   13), so this milestone uses that rate rather than the screen's. Commands carry the tick they apply to (raised by
   the expert review): a walk command is queued by the input and applied at the start of the next tick, with that
   tick's number, which is what the determinism test replays and the seed of milestone 13's history of
   unacknowledged commands (PLAN 3: "record a match's inputs and replay them").
3. **Movement as a functional core**: a movement state (the character's position on the ground and its
   `move_goal`, the glossary's term; its type's name enters the glossary in the pull request if it is a new
   domain term) and two operations: **walk to** a point on the ground (sets the `move_goal`) and **step** one tick
   against a `Heightmap` (returns the next state). Movement is **kinematic and follows the ground** (PLAN 2: "no
   climbing, gliding or elaborate character physics"; ROSE-style movement): each tick the character moves in a
   straight line, seen from above, towards its `move_goal` at the speed of D3 (its direction the normalized 2D
   vector to the goal, so the distance per tick is the same in every direction; roseonline-like split the speed
   between x and z by the angle and walked about 29% slower diagonally, found by the expert review), and its
   height is the ground's,
   `height(x, z)`, the plane of the drawn triangle; no gravity, no falling, no jumping. It stops exactly on the goal
   when the remaining distance is no longer than one tick's move. A new goal replaces the previous one; a goal equal
   to the position is no movement. A tick that would end outside the heightmap, or on ground steeper than the limit
   of D1 (measured as D2 says), does not move the character and clears the `move_goal`: it stops where it is (D1
   says whether it stops or slides; D8 says what happens when it already stands on steep ground). The speed is
   read as D9 decides. All calls to `height` and the slope query go through one private function of `rol-sim`, so
   milestone 7 swaps them for a region-level query in one place. Nothing here is DDD (the server's aggregates are milestone 12's); the rules
   are functions the server's `Player` will call.
4. **The slope of the ground in `rol-world`** (D2): a query for how steep the ground is at a point, from the normal
   D2 chooses; with D2's recommendation, the **gradient of the drawn triangle** containing the point (dh/dx, dh/dz,
   from which its flat normal follows; the name is the implementer's), which is exactly the plane `height(x, z)`
   lies on. No angle is computed: `rol-sim`'s walkable test compares `(dh/dx)² + (dh/dz)²` with the square of the
   limit's tangent, written as a literal (`acos` or `atan` would break item 1's floating-point practice; raised by
   the expert review, made consistent by the planner review). The generator's formula for a triangle's slope
   (`app::generated_terrain::steepest_triangle`) can move into `rol-world` to share one definition, as long as the
   committed heightmap stays byte-identical. On a sample or an edge shared by two triangles, the same tie rule as
   `height` (the triangle `locate` picks), so the query has one answer everywhere. `normal(x, z)` stays what the
   GPU shows (lighting); the two are documented side by side.
5. **The fixed-step loop in the client** ("fix your timestep"; CONVENTIONS 7.1, rule 3): in the update phase,
   `app::session` adds the frame's real time to an **accumulator**, kept as an integer `Duration` (raised by the
   expert review: integer time does not drift; the absolute `seconds: f32` `Session::update` takes today loses
   resolution as it grows, 7.8 ms near 2^16 s, about 18 hours, so time enters as a `Duration` too), and steps as many ticks of `rol-sim` as fit,
   keeping the previous and the current state; at most a few ticks per frame (a cap, for example 5, with the excess
   time dropped and logged; a technical bound, not a design number), so a long stall (a breakpoint, a window drag on some platforms) does not make the
   next frame try to catch up for seconds (the "spiral of death"). The extract phase draws the character **between
   the last two states**, at the fraction of a tick left in the accumulator (`alpha`): x and z interpolated
   linearly, and the drawn height the ground's at that point, so the capsule never floats above or sinks into a
   fold of the ground between ticks. The interpolation is presentation, not a rule: it changes nothing in the
   state. The accumulator and the interpolation are a pure type outside `Session` (which owns a `Renderer` and needs
   a GPU), so they are tested without one. Captures keep a fixed frame step of 1/60 s, now a `Duration` **rounded
   up to 16 666 667 ns**, so three frames are at least one tick (50 000 001 ns) and ticks fall exactly on frames 3,
   6, 9...; a test pins it (found by the planner review: 1/60 s is not a whole number of nanoseconds, and the
   truncated 16 666 666 ns would make three frames 2 ns short of a tick and move every tick to frames 4, 7, 10;
   today's `Duration::from_secs_f32(1/60)` happens to give 16 666 668 ns). Every capture is the same every run.
6. **The character in the scene** (`scene::character`, the seed of milestone 12's mirror; CONVENTIONS 7.1, rule 1):
   holds the two sim states and the interpolation, and extracts every frame what is drawn: the capsule (D6) at the
   interpolated position, and as debug shapes the `move_goal` (a small marker on the ground, like milestone 5's
   mouse marker, while the character is walking), with D10's recommendation the unwalkable triangles near the
   character behind a debug key, and, as developer text in the overlay, "character: x, y, z" with
   the tick number. It starts at a **spawn point** on the flat area at height 0 chosen **outside what the main
   view's default camera sees** (behind its eye, for example around (9, 0, 13)), so milestones 3 to 5's acceptance
   tests, which capture the main view, see nothing new (D5). The character is **not** one of `Scene::objects`
   (found by the expert review): those are cubes, the scene draws a debug box around each one and the acceptance
   tests read them as cubes (`cube_bounds`); the extract phase builds the frame's list of mesh instances in a
   reused buffer, the objects and then the character (CONVENTIONS 7.1, rule 1).
7. **Drawing the capsule** (D6): with D6's recommendation, a capsule mesh built on the CPU (`MeshData`, milestone
   2's vertex and 16-bit indices: a cylinder and two half-spheres, normals pointing out, counter-clockwise seen
   from outside), registered with the renderer before the first frame, which returns an opaque **`MeshId`**, as
   terrains and materials already are (milestone 4, D3; milestone 5, item 8). `MeshInstance` gains the id of its
   mesh; the cube becomes the first registered mesh, so the existing objects keep drawing exactly as before, and
   the frame's instances are drawn grouped by mesh. Every registered mesh has a **bounding box computed from its
   vertices** (D6), which replaces `cube_bounds` wherever a mesh's bounds are needed (the tests, the overview's
   capsule bounds, later culling). The capsule has a flat material of its own: milestone 4's model is texture
   times tint, so it uses a **1 × 1 white texture made in code** (no new asset file) and a tint distinct from the
   terrain's layers and the debug colors, so the acceptance tests can find it. Its origin is the center of its base, at the feet (the expert review: what a
   skinned glTF character has in milestone 15), so the instance's translation is the point on the ground. The
   renderer still never reads the scene.
8. **The chase camera** (`scene::camera`, a second controller producing a `Viewpoint`; CONVENTIONS 7.1, rule 2;
   PLAN 2 "Chase camera"): it orbits an **aim point** at the character's head (the interpolated position plus the
   head height of D3), turned by dragging (yaw, pitch within the limits of D3) and zoomed by the wheel (the range
   of D3), like the orbit camera, whose angle math it reuses. Every frame, after the character is placed, it keeps
   itself out of the ground (D7): with D7's recommendation, (d), **one ray against the ground raised by a
   margin**: `Heightmap::raycast` from the aim point lowered by the margin, along the direction to the wanted eye,
   over `[0, wanted distance]`, which is the original ray against `height(x, z) + margin`; the eye stops at the
   hit. Since the aim point is above that raised surface (1.6 m against 0.5 m), the whole segment from the aim
   point to the eye stays at least a margin above the ground, and the eye stays **on the line through the aim
   point**: it moves closer, it is never lifted straight up, since lifting it would move the aim point off the
   image's center, and the view's direction must keep coming from the angles, never from the rounded eye
   (milestone 3's rule, `OrbitCamera::viewpoint`). Where the eye is off the cell there is no ground under it, so the
   ray (which leaves the cell) is the only check there. The chase camera can contain an `OrbitCamera` (target the
   aim point, distance the pulled-in one) plus the wanted distance, so `Cameras::active()` and `Capture` keep
   their types (expert review). The pulled-in distance may go below the zoom's minimum, which bounds only the wanted
   distance, or the camera would enter a hill close behind the character. Pulling in is immediate (the camera is never
   inside a hill for even one frame) and going back out to the wanted distance is gradual (a rate in meters per
   second, as roseonline-like's `CollidableChaseCamera` does, 10 m/s), so the view does not jump. The margin keeps
   the near plane's corners out of the ground: the near plane is 0.1 m away, and its corners are about 0.131 m from
   the eye at 16:9 (0.145 m at 21:9), which on a 48° slope needs a vertical clearance of about 0.131 / cos 48° ≈
   0.20 m; a margin of 0.5 m (the reference's `COLLISION_BUFFER`) covers it (corrected by the expert review: the
   first draft compared with the near plane's half-diagonal, 0.085 m). The wheel changes the wanted distance, not the pulled-in one. The
   camera is presentation: it reads the ground, it never changes the simulation.
9. **Views** (D5): with D5's recommendation, the chase camera is a new view, **"character"**, the window's start
   view and the first of the `F` cycle (character, main, overview, far); the main, overview and far views stay as
   they are, for the acceptance tests and as developer views. The overlay names the view as before.
10. **Click to walk** (D4): with D4's recommendation, the left button both clicks and drags, told apart by how far
    the cursor moved between press and release (PLAN 2, ROSE-style controls; roseonline-like's `DragClickGuard`
    uses 4 pixels): a release within the threshold is a **click**, anything beyond is a **drag** that turns the
    active camera and never walks. The threshold is in logical pixels (scaled by the window's scale factor, so it
    feels the same on a Retina display). The camera turns only once the cursor has crossed the threshold, then by
    the whole movement since the press, so a click never turns the view (today `window.rs` turns it on every
    movement while the button is held); the state resets when the cursor leaves the window or the window loses
    focus (press, leave, release outside is not a click). The click's goal is the ground point **under the cursor
    at the press** (the frame's ground point, milestone 5's ray through the cursor, what the marker showed),
    acted on at the release: the chase camera moves with the character between press and release, so casting again
    at the release would send it elsewhere than where the owner aimed (these three refinements of D4 (a) come from
    the expert review). If that point exists, the click tells the character to walk there, in any view that shows the ground (a quick way to send it across the cell from the
    overview). A click on the background does nothing. The click-or-drag logic is a small pure type in `app`
    (input handling is `app`'s role, CONVENTIONS 7.1), tested without a window; the planned `input` module (actions
    and remappable keys) waits for the milestone that needs remapping.
11. **Seeing it in captures** (the verification mode, CONVENTIONS 2.3): `--character` selects the chase view, like
    `--far` and `--overview`, and `--walk-to <x>,<z>` tells the character to walk to that point at frame 0, so an
    agent sees the result of a walk after N frames without a mouse. The acceptance tests use the same path.
12. **Recording the design**: the pull request writes the owner's answers to D1 and D3 (the maximum walkable slope,
    the speed and the character's provisional size) into `docs/DESIGN.md` (sections 3 and 4), marked as decided
    for now (the provisional capsule does not answer section 14's open question on proportions, which stays
    open), and records the decisions in `docs/PLAN.md`, including the wording of PLAN 2's "Chase camera" row if
    D7 changes it.

## Out of scope

- The network, the server and authority (milestone 12); prediction, reconciliation and the server's correction
  (milestone 13). Here the client runs `rol-sim` alone, as the authority of a single player.
- Pathfinding: the character walks in a straight line and stops where it cannot go. A* on a grid over the
  heightmap is for monsters (milestone 14); whether players get it too is a later question (Notes for the plan).
- Collision with objects and other characters: the test cubes are not obstacles, the capsule walks through them
  (props with collision come with the cooker and the props, milestones 9 and 10; characters with milestone 13).
- Facing and turning, animation, a real character model, equipment: milestone 15. The capsule is symmetric, so it
  has no facing yet.
- Walking and running as two speeds, jumping, swimming, falling, sliding down slopes by gravity: not planned now
  (one speed, D3).
- Several cells, walking across a cell's border, a region-level height and slope query: milestone 7. The cell's
  edge is the edge of the world here.
- Keyboard movement (`W`, `A`, `S`, `D`): not ROSE's controls (PLAN 2); not planned.
- Camera turning by itself to stay behind the character: not ROSE-style; the owner turns it.
- A decal for the move goal or the selection circle: milestones 14 and 16; a debug marker here.
- Remappable keys and the `input` module: with the game interface (milestone 14 or later).
- Collision of the orbit (main) camera with the ground: it is a developer view and may still go through hills.

## Decisions needed before starting

Each decision lists the options with the facts behind them and the drafter's recommendation, then the views of the
later agents and the owner's choice. Facts checked on 2026-12-18 against the code of pull request #12 (branch
`m05-terrain-one-cell`) and roseonline-like's client; the expert review (`game-architect`, 2026-12-18) measured the
committed heightmap, checked glam 0.34.3's and winit 0.30.13's sources and compiled the accumulator comparison with
rustc 1.100.1. No new dependency is proposed. D8 to D10 were raised by the expert review, D11 and D8's option (c)
by the planner review.

- **D1. The maximum walkable slope and what happens there** (answered 2026-12-21) (design, absent from `docs/DESIGN.md`; milestone
  5's note for this milestone). How steep can the ground be before the character cannot walk on it, and what does
  it do at the limit? The same rule will be the server's (milestone 12 runs `rol-sim`) and will mark the blocked
  squares of milestone 14's A* grid (PLAN 3, "Navigation"), so monsters and players agree on where one can go.
  Facts about the test cell (`app::generated_terrain`): the generator limits slopes to `MAX_SLOPE`, tan 48°, before
  quantizing heights to steps of 1/256 m, so the committed file's steepest triangle is 48.11° (measured by the
  expert review; the first draft said "just under 48°"); rock fades in between slopes of about 29° and 36°
  (`ROCK_SLOPES`, 0.55 to 0.72 rise over run). Measured on the committed heightmap by the expert review: a limit of
  35° blocks 8.78% of the triangles (8 patches, the largest 2 008 m²), 40° blocks 3.28% (4 patches: 1 145, 901,
  149 and 22 m²), 45° blocks 0.89% (2 patches: 364 and 247 m²). For reference, Unreal's documentation ("Walkable
  Slope") says its character's walkable floor angle defaults to around 45 degrees (the first draft also cited
  Unity's default, which neither agent could verify, so it was removed).
  - The value: **(a) no limit** (everything the terrain shows is walkable; the generator keeps slopes under 48°);
    **(b) 45°** (the engines' usual default: in the test cell only the steepest patches, 45° to 48°, are blocked);
    **(c) 35°** (about where the test cell's rock is full: "rock means you cannot climb" reads well on screen, and
    much of the hills' steep side is blocked); or another value from the owner.
  - At the limit: **(i) stop**: the tick that would end on too-steep ground does not move and the `move_goal` is
    cleared, so the character stops at most one tick's move (0.25 m at 5 m/s) before the border, going up or down
    (a cliff is a wall both ways, as an A* grid marks it); **(ii) slide along the border**: the move's part along
    the edge of the steep triangle is kept, so the character skirts the steep ground towards its goal; feels better
    with no pathfinding, more code and more tests (corners, two steep neighbors), and a server rule to match;
    **(iii) stop only going up**, downhill always allowed.
  - **Recommendation: a limit with (i) stop**, the value the owner's; the drafter leans to **(b) 45°**: the common
    default, it blocks little while the world is a test cell, and it can be lowered once the art style and the real
    terrain (milestone 19) show what reads as climbable. (i) is the smallest rule that the server and the A* grid
    can share exactly; (ii) can come later, with a measured need.
  - **Expert view** (`game-architect` review, 2026-12-18): **keep** a limit with (i) stop; 45° is technically
    sound. With no pathfinding for players, a limit that blocks little means fewer clicks that end with the
    character standing still for no visible reason. The cost is visual: rock shows from 29° to 36°, so at 45° the
    character climbs rock and stops where the owner sees no reason; the `[owner]` check "stops at the foot of the
    slope" is then hard to see, so either draw the unwalkable triangles near the character with debug lines (now
    D10) or choose 40°; the value stays the owner's. Two holes to close: (1) as written, a character already on
    steep ground (a bad spawn, a GM teleport in milestone 12, a knockback, a terrain edit, a lowered limit) can
    never leave, since every tick ends on steep ground: block only **entering** steep ground (now D8); (2) express
    the limit as a gradient (rise over run, the tangent written as a literal, like the generator's `MAX_SLOPE`) and
    compare `(dh/dx)² + (dh/dz)² > tan²`, with only correctly rounded operations, so the client and the server
    never disagree at the border because of an `acos`. Checking only the tick's end point lets a step cut across
    the corner of a steep triangle in slivers thinner than one move (0.25 m at 5 m/s): acceptable now, worse with
    speed buffs (milestone 17: 0.5 m per tick at 10 m/s); a check along the segment, reusing the raycast's DDA and
    stopping exactly at the border, is cheap later, since the rule lives in one function of `rol-sim` that both
    sides call. (ii) sliding can wait, as the drafter says.
  - **Synthesis** (the agent working with the owner, 2026-12-21): follow both: a limit with **(i) stop**, at
    **45°**, together with D10 (a) (the debug key) and D8 (c) (leaving steep ground without climbing it), which
    close the two holes the expert found. 45° leaves the test cell almost all walkable, so with no pathfinding the
    owner rarely sees the character stop for no reason, and the debug key makes the two blocked patches visible for
    the `[owner]` check; the value is design and cheap to change (one literal), so it can drop to 40° or 35° when
    milestone 19's generator makes "rock means you cannot climb" true. Checking the end point only is enough until
    speed buffs exist (the note for milestone 17).
  - **Owner's choice** (2026-12-21): the synthesis: a limit of **45°** where the character **stops** ((i), both ways), with D8 (c) and D10 (a).
- **D2. Which normal measures the slope** (answered 2026-12-21) (milestone 5's note: "choose between the triangle's flat normal and
  the smoothed normal for gameplay").
  - **(a) The flat normal of the drawn triangle** (scope item 4): the plane `height(x, z)` lies on, so the slope the
    character is judged by is exactly the ground it stands on; one value per triangle, cheap, and an A* grid
    (milestone 14) can mark whole squares from the same two triangles. The border between walkable and blocked
    follows the triangles' edges, a zigzag at 1 m.
  - **(b) The smoothed normal**, `normal(x, z)` (the barycentric blend of the vertex normals, what the lighting
    shows): a smoother border, but a triangle steeper than the limit can be walkable where its neighbors are gentle
    (and the reverse), so the rule and the surface the character stands on disagree; and its value at a point
    depends on samples two squares away.
  - **Recommendation: (a)**, the triangle's flat normal: gameplay judges the ground the character stands on;
    smoothing is for the eye.
  - **Expert view**: **keep (a)**, the drawn triangle's flat normal: it is the surface `height(x, z)` lies on and
    what milestone 14's A* grid can mark. The `rol-world` query should return the triangle's **gradient**
    (dh/dx, dh/dz), from which the normal and the angle follow. The formula already exists in
    `app::generated_terrain::steepest_triangle` (triangle +x: (h10 − h00, h11 − h10); triangle +z:
    (h11 − h01, h01 − h00)); moving it into `rol-world` gives the generator, `rol-sim` and the A* one definition. On
    the diagonal, `Half::of`'s tie rule (the +x triangle wins) applies too, as the spec says.
  - **Synthesis** (the agent working with the owner, 2026-12-21): follow both, who agree: (a), the drawn triangle's
    gradient, one formula in `rol-world` shared by the generator, `rol-sim` and later the A* grid. The rule then
    judges exactly the ground the capsule stands on, and the zigzag border at 1 m is invisible at the character's
    scale.
  - **Owner's choice** (2026-12-21): the synthesis: (a), the drawn triangle's gradient, one formula in `rol-world`.
- **D3. The character's and the camera's numbers** (answered 2026-12-21) (design: `docs/DESIGN.md` has no movement speed and leaves
  the character's proportions open, section 14: "realistic or ROSE's chibi style"). The values are provisional
  constants, recorded in `DESIGN.md`, and revisited with the real character (milestone 15).
  - **Speed** (one speed, horizontal, the same uphill and downhill): about 1.4 m/s is a person walking, about 5 m/s
    a person running. At 5 m/s the 256 m cell is crossed in about 51 s and the 8 km region in about 27 min; at
    7 m/s, 37 s and 19 min. Measured horizontally (simple to validate on the server: distance seen from above per
    tick), a 40° slope is climbed about 1.3 times faster along the ground; measured along the ground, hills slow
    the character down.
  - **Capsule**: 1.8 m tall with a 0.35 m radius (a person), or about 1.2 m (chibi proportions); the head height the
    camera aims at, for example 0.2 m below the top.
  - **Chase camera**: zoom from 2 m to 30 m (the orbit camera's range before milestone 5 zoomed it out to 300 m; the
    plan treats zoom as an LOD parameter, so its maximum bounds what must be drawn in detail, PLAN 2), starting at
    12 m, looking down at 30° (roseonline-like's default vertical angle) from behind the spawn (yaw 0.6, the orbit
    camera's); pitch from about 20° below the horizon (roseonline-like's chase camera allows -20°) to the orbit
    camera's 83° above; going back out after being pulled in at 10 m/s (the reference's rate; a feel number).
    The acceptance test with the hill depends on the starting yaw.
  - **Recommendation**: 5 m/s horizontal; a 1.8 m capsule with a 0.35 m radius, aim at 1.6 m; zoom 2 to 30 m from
    12 m, starting at pitch 30° and yaw 0.6, pitch -20° to 83°, back out at 10 m/s. Plain numbers that feel like the reference and keep the camera close, all easy to
    change.
  - **Expert view**: **keep the numbers**, with two changes of form. (1) **The speed is an input, not a constant of
    the crate**: the step reads it from the movement state or takes it as a parameter, since milestone 14's
    monsters use the same function with another speed and milestone 17 brings a movement speed attribute (ROSE has
    `MOVE_SPEED`); 5 m/s becomes the default recorded in `DESIGN.md` (now D9). Horizontal speed is right: the
    server's check is trivial. (2) **The capsule's size belongs to `scene`**: movement is a point on the ground with
    no collision, so the size is presentation; the mesh's origin at the center of its base, at the feet (now in
    scope item 7). Zoom 2 to 30 m from 12 m is fine, but the minimum bounds only the wanted distance: the
    pulled-in distance must be allowed below 2 m, or the camera enters the hill (the reference's
    `max(collision − buffer, minDistance)` does enter the terrain on close slopes; now in scope item 8). Pitch -20°
    to 83° is fine; at -20° on flat ground the camera always pulls in to about 3.2 m (aim at 1.6 m, margin 0.5 m),
    which is expected and what the reference does.
  - **Synthesis** (the agent working with the owner, 2026-12-21): follow both, who agree on the numbers: 5 m/s
    horizontal (as a default carried by the movement state, D9), a 1.8 m capsule with a 0.35 m radius whose size
    lives in `scene`, aim at 1.6 m, zoom 2 to 30 m from 12 m (the pulled-in distance free to go below 2 m), pitch
    -20° to 83° starting at 30°, yaw 0.6, back out at 10 m/s. All are provisional feel numbers, recorded in
    `DESIGN.md` and revisited with the real character in milestone 15; the owner will judge them in the window
    (the `[owner]` checks) and any can change in one line.
  - **Owner's choice** (2026-12-21): the synthesis: 5 m/s horizontal (the default, D9), a 1.8 m capsule with a 0.35 m radius, aim at 1.6 m, zoom 2 to 30 m from 12 m, pitch -20° to 83° starting at 30°, yaw 0.6, back out at 10 m/s; provisional, revisited in milestone 15.
- **D4. Clicking and dragging with the mouse** (answered 2026-12-21) (PLAN 2 decided "click on the ground to walk, drag to rotate
  the camera (telling clicks from drags)"; which buttons and the details are open). Today the left button drags the
  orbit camera.
  - **(a) The left button does both**, told apart by a threshold: released within 4 pixels of where it was pressed
    is a click (walk), beyond is a drag (turn the camera); the click acts on release, since only then is it known
    not to be a drag (a click therefore starts walking when the button comes up). What PLAN 2 describes and
    roseonline-like does (`DragClickGuard`, 4 pixels).
  - **(b) Left click walks, right drag turns the camera**: no threshold and the walk starts on press, but two
    buttons, and the left button stops turning the camera (a change for the owner's habit since milestone 2).
  - **(c) (a), and holding the button down keeps walking towards the cursor**: the goal follows the cursor while
    the button is held without dragging; but holding and moving the mouse is exactly a drag, so the two conflict.
  - **Recommendation: (a)** with a 4-pixel threshold in logical pixels, as the plan and the reference describe.
  - **Expert view**: **keep (a)**: the left button, 4 logical pixels, acting on release; on a Mac trackpad dragging
    with the right button is awkward, an argument for (a); (a) adds the click's duration to the input latency, which
    (b) avoids at the cost of two buttons. Three refinements: (1) the goal is the ground point **at the press**
    (the frame's `pointed`, what the marker showed), acted on at the release: between press and release (80 to
    150 ms) the chase camera moves with the character, about 0.5 m at 5 m/s, so casting the ray again at the
    release sends the character elsewhere than where the owner aimed (and saves a raycast); (2) the camera turns
    only once the threshold is crossed, then applies the movement accumulated since the press: today `window.rs`
    turns on every movement while the button is held, so a shaky click turns the view and moves the target; (3)
    reset the state when the cursor leaves the window or it loses focus (press, leave, release outside is not a
    click), with a test. Minor: on macOS winit 0.30.13 delivers the first click on an inactive window
    (`accepts_first_mouse` is `true` by default), so clicking to focus the window will make the character walk;
    polish, can wait.
  - **Synthesis** (the agent working with the owner, 2026-12-21): follow both: (a), the left button for both, 4
    logical pixels, acting on release, with the expert's three refinements already in scope item 10 (the goal from
    the press, turning only past the threshold, resetting on leaving the window). It is what PLAN 2 already
    decided and keeps the owner's habit since milestone 2 (left drag turns the camera); the focus click is a
    polish note.
  - **Owner's choice** (2026-12-21): the synthesis: (a), the left button for both, 4 logical pixels, acting on release, with the expert's three refinements.
- **D5. The chase camera and the existing views** (answered 2026-12-21) (a trade-off the plan does not settle). Milestones 3 to 5's
  acceptance tests capture the main view (the cubes, their boxes, the depth cut, the mipmap grid) and the overview
  (the terrain's three tests); a capsule and a camera that follows it change what those views show.
  - **(a) A new "character" view**, the window's start view and the first of the `F` cycle (character, main,
    overview, far); the character spawns where the main view's default camera does not see it (scope item 6), so
    the main view's tests are unchanged; `--character` selects it in captures. The overview sees the whole cell, so
    the capsule (about 2 m, a few pixels from 450 m) may cover a pixel the terrain tests sample: those tests then
    skip the pixels inside the capsule's projected bounds (rewritten by design, not weaker: every terrain pixel
    still checked is checked as before), if the spawn point does not already avoid them.
  - **(b) The chase camera replaces the main view**: one game view, the character spawns among the test objects,
    and the main view's acceptance tests (axes, boxes, depth, mipmaps, texture, sRGB, MSAA, capture repeatability)
    are rewritten for the chase camera's framing.
  - **(c) Like (a), but the test views leave the window**: the window has only the chase camera (the game), and the
    main, overview and far views exist only in captures and tests.
  - **Recommendation: (a)**: no rewrite of eight acceptance tests, and the developer views stay one key away for the
    owner; the start view is the game.
  - **Expert view**: **keep (a).** The spawn was checked: the main view's default eye is at about
    (6.10, 6.22, 8.92), and (9, 0, 13) is 1.8 m behind the eye (the capsule's top 2.6 m behind), inside the flat
    area (15.8 m from the origin; its radius is 18 m). From the overview the capsule is about 4 pixels tall. An
    implementation trap: the character must not join `scene.objects` (debug boxes, the acceptance tests and
    `object_rectangles` treat them as cubes; now in scope item 6), and skipping "the capsule's projected bounds" in
    the overview's tests needs code of its own, since `object_rectangles` covers only `scene.objects`. `Capture`
    holds an `OrbitCamera`: the chase camera can **contain** one (target = the aim point, distance = the pulled-in
    one) plus the wanted distance, so `Cameras::active()` and `Capture` keep their types.
  - **Synthesis** (the agent working with the owner, 2026-12-21): follow both: (a), a new "character" view that
    starts the window, with the spawn the expert checked, (9, 0, 13). The thirteen acceptance tests of milestones 3
    to 5 stay as they are, which is the strongest proof this milestone broke nothing, and the developer views stay
    one key away.
  - **Owner's choice** (2026-12-21): the synthesis: (a), a new "character" view, the window's start view, spawn at (9, 0, 13).
- **D6. How the character is drawn** (answered 2026-12-21) (the roadmap says "a capsule"; the renderer draws only the 2 m cube
  today, `Renderer::cube`, and `MeshInstance` names no mesh).
  - **(a) A capsule mesh and mesh ids** (scope item 7): a CPU-built capsule (`MeshData`, 16-bit indices: a few
    hundred vertices), registered like terrains and materials, and `MeshInstance` names its `MeshId`. The renderer
    learns to draw more than one mesh, which the cooker's props (milestone 9) and the character (milestone 15) need
    anyway, and the mesh generator is tested on the CPU (closed, normals out, winding).
  - **(b) The cube, scaled** to the capsule's size (0.7 × 1.8 × 0.7 m, a "box character"): no renderer change at
    all; not a capsule, and its sharp corners make the ground contact look wrong on slopes.
  - **(c) A wireframe capsule in debug lines**: no renderer change, but debug drawing is a developer tool
    (CONVENTIONS 7.1, rule 5), not the game's picture, and the acceptance tests could not tell it from the debug
    boxes.
  - **Recommendation: (a)**: what the roadmap names, a small step the next milestones take anyway, and the only
    option with a solid, lit shape the tests can find. (b) is the trim if the owner wants a smaller milestone.
  - **Expert view**: **keep (a)**, a capsule mesh with `MeshId`: the step milestone 9's cooker needs anyway, at a
    small cost. Details: the origin at the feet (D3); one bounding box per registered mesh, computed from its
    vertices, instead of `cube_bounds`, so tests and later culling (milestones 9 and 10) have correct bounds for
    meshes that are not cubes; a "flat" material needs a texture since the model is texture times tint, and a 1 × 1
    white texture made in code serves, with no new asset file; draw grouped by mesh. (b) only if the owner wants a
    smaller milestone.
  - **Synthesis** (the agent working with the owner, 2026-12-21): follow both: (a), a capsule mesh with `MeshId`,
    and take the expert's details into scope item 7: a bounding box per registered mesh computed from its vertices
    (the overview's tests need the capsule's bounds anyway, and `cube_bounds` cannot give them), a 1 × 1 white
    texture made in code for the flat material (no new asset), and draws grouped by mesh. It is the step milestone
    9 takes anyway, and a lit, solid capsule is what makes this milestone look like a game.
  - **Owner's choice** (2026-12-21): the synthesis: (a), a capsule mesh with `MeshId`, with a bounding box per mesh, a 1 × 1 white texture made in code and draws grouped by mesh (scope item 7).
- **D7. How the chase camera stays out of the ground** (answered 2026-12-21). PLAN 2's "Chase camera" row says it "never goes below
  the ground and moves closer when terrain gets in the way ... querying the terrain height directly instead of
  casting rays against the mesh"; it was written before milestone 5 built an exact ray against the heightmap.
  - **(a) A ray against the heightmap plus a height floor** (the first draft's scope item 8): `rol-world`'s exact raycast from the aim
    point to the wanted eye pulls the eye in before the first hit, and the eye is kept a margin above
    `height(x, z)`. Covers both cases (a hill between the character and the camera; the camera low over the ground
    behind it). It queries the world's data, not the drawn mesh (which is what the plan's row rules out: the
    reference cast rays against the scene's mesh), so only the row's wording changes: "casting a ray against the
    heightmap (`rol-world`), never the drawn mesh".
  - **(b) Only the height floor**: the eye never goes under the ground, but a hill between the character and the
    camera hides the character (what roseonline-like added the ray for).
  - **(c) Heights sampled along the segment** from the aim point to the eye: approximate, can miss a thin ridge,
    and a step to tune; the exact raycast already exists.
  - **(d) One ray against the ground raised by the margin** (raised by the expert review, below): the raycast from
    the aim point lowered by the margin, along the direction to the wanted eye; the eye stops at the hit. It covers
    both of (a)'s cases with one query, keeps the eye on the line through the aim point (so the aim point stays at
    the image's center and the direction keeps coming from the angles), and the three properties the tests check
    hold by construction.
  - **Recommendation: (d)**, changed from the first draft's (a): as (a) was written, its second check (a floor
    under the eye) either lifts the eye straight up, which moves the aim point off center against this spec's own
    criterion, or has to search along the line, which is (d) done the long way (an inconsistency found by the
    expert review and the planner review). The first draft's reasons stand: exact, already written and tested.
  - **Expert view**: **keep (a), but reframe the height floor**, the one real disagreement with the drafter. Keeping
    the eye a margin above `height(x, z)` by lifting it vertically, as `CollidableChaseCamera` does (it sets the
    camera's location without re-aiming), moves the aim point off the image's center, against the spec's own
    criterion; the only way out would be `forward = aim − eye`, which breaks milestone 3's rule (the direction comes
    from the angles, not the rounded eye). Instead, **one raycast against the surface raised by the margin**:
    `ground.raycast(aim − margin·Y, direction, 0, wanted_distance)`, the parallel ray lowered by the margin, which
    is the original ray against `h(x, z) + margin`. Since the start is above that surface (1.6 m against 0.5 m),
    the whole segment from the aim point to the eye stays at least `h + margin`; the eye stays on the line through
    the aim point, which stays centered with `forward` from the angles; the test's three properties (eye ≥ h +
    margin, no ground between aim point and eye, aim point centered) hold by construction. The frame's distance is
    `d = min(d_previous + rate·dt, hit_or_wanted)`: pulling in is immediate, going out gradual (the reference: 10
    units per second). The margin that matters is the distance from the eye to the near plane's corners (0.131 m at
    16:9, 0.145 m at 21:9), divided by cos of the slope (about 0.20 m at 48°), not the half-diagonal; 0.5 m, the
    reference's `COLLISION_BUFFER`. The spec's new wording for PLAN 2 is right.
  - **Synthesis** (the agent working with the owner, 2026-12-21): follow both, who now agree: (d), the expert's
    reframing of (a), one ray against the ground raised by 0.5 m. One query covers both cases, reuses milestone 5's
    exact raycast, and keeps the image centered on the character by construction, which is what the tests check.
    PLAN 2's "Chase camera" row is reworded to "a ray against the heightmap (`rol-world`), never the drawn mesh".
  - **Owner's choice** (2026-12-21): the synthesis: (d), one ray against the ground raised by 0.5 m.
- **D8. Leaving steep ground** (answered 2026-12-21) (raised by the expert review). As D1 (i) is written, a tick that would end on
  ground steeper than the limit does not move. A character already standing on steep ground (a spawn on a slope, a
  GM teleport in milestone 12, a knockback in milestone 14 or later, an edited terrain in milestone 19, a limit
  lowered later) then never moves again, since every tick ends on steep ground.
  - **(a) Block only entering steep ground**: a tick that starts on walkable ground and would end on steep ground
    does not move; a tick that starts on steep ground may go anywhere inside the cell. One more test.
  - **(b) Keep the rule as written**, and make sure nothing puts a character on steep ground (spawn checks, a
    teleport that refuses steep points): every later feature that moves a character must remember it.
  - **(c) From steep ground, allow a tick only if it ends on walkable ground or does not climb** (its end height
    no higher than its start) (raised by the planner review): with (a), every tick up a cliff starts on steep
    ground and is allowed, so a character put at the foot of a steep patch (a knockback, a GM teleport) could walk
    up it, breaking D1's "a cliff is a wall both ways" and the agreement with milestone 14's A* grid; (c) lets it
    out but never further up. One more test: a character on a steep triangle cannot go higher.
  - **Recommendation: (c)**, changed from the first draft's (a) after the planner review: as easy to share with the
    server, and it never strands a character nor lets one climb a cliff.
  - **Expert view**: **(a)**: block only the entry into steep ground (a tick that starts walkable and ends steep);
    from steep ground any movement is allowed; it needs a test the spec did not have. (Given before option (c)
    existed.)
  - **Synthesis** (the agent working with the owner, 2026-12-21): follow the drafter, **(c)**, departing from the
    expert's (a) only because (c) did not exist when the expert answered, and (c) meets the expert's own goal: a
    character on steep ground is never stranded, since going down or level is always allowed. (a) has a hole the
    expert's concern did not cover: from steep ground every tick is allowed, so a character put on the lowest steep
    triangle of a cliff could walk all the way up it, one tick on steep ground after another, and the client, the
    server and milestone 14's A* grid would disagree about where one can go. The cost is the same (one comparison
    of two heights, correctly rounded) plus one test.
  - **Owner's choice** (2026-12-21): the synthesis: (c), from steep ground a tick is allowed only if it ends on walkable ground or does not climb.
- **D9. The speed: a constant or an input of the rule** (answered 2026-12-21) (raised by the expert review).
  - **(a) An input**: the movement state carries its speed (or the step takes it as a parameter); the character's
    is D3's default, recorded in `DESIGN.md`. Milestone 14's monsters walk with the same function at their own
    speed, and milestone 17's movement speed attribute (ROSE's `MOVE_SPEED`) changes it without touching the rule.
  - **(b) A constant of `rol-sim`**: the simplest now; the rule is refactored when monsters or speed changes
    arrive.
  - **Recommendation: (a)**: it costs a field now and keeps the server's rule from changing shape later.
  - **Expert view**: **(a)**, as part of its view of D3: the speed is an input, 5 m/s the default in `DESIGN.md`;
    it costs nothing now and avoids refactoring the rule later.
  - **Synthesis** (the agent working with the owner, 2026-12-21): follow both: (a), the speed carried by the
    movement state, 5 m/s the default in `DESIGN.md`. One field now, and the rule the server runs in milestone 12
    keeps its shape when monsters (milestone 14) and speed buffs (milestone 17) arrive.
  - **Owner's choice** (2026-12-21): the synthesis: (a), the speed is carried by the movement state, 5 m/s the default.
- **D10. Showing where the ground is too steep** (answered 2026-12-21) (raised by the expert review). With a limit of 45° (D1 (b)),
  rock from 29° up is walkable and only two small patches of the test cell are blocked, so the owner cannot see why
  the character stops, and the `[owner]` check that it stops at a steep slope is hard to perform.
  - **(a) Debug lines over the unwalkable triangles near the character** (for example within 20 m), with
    milestone 3's immediate-mode debug lines, always on or behind a key: a small item, and it shows the rule at
    work.
  - **(b) Nothing**: the owner finds the steep patches by trying, or reads the slope in the overlay.
  - **(c) Choose a lower limit in D1** (40° or 35°), where blocked ground coincides more with the rock layer.
  - **Recommendation: (a) behind a key** (for example `G`), off by default, so the game view stays clean; it is
    useful whatever D1's value, and the walkable rule is what milestone 14's A* grid will draw too.
  - **Expert view**: optional, but recommended if D1 is 45°: debug lines over the unwalkable triangles near the
    character (a small item; immediate mode already exists); otherwise choose 40°.
  - **Synthesis** (the agent working with the owner, 2026-12-21): follow both, given the synthesis of D1 (45°):
    (a), debug lines over the unwalkable triangles within 20 m of the character, behind `G`, off by default. It is
    what lets the owner see and perform the "stops at the foot of the slope" check, it shows the walkable rule the
    A* grid will reuse, and it costs a small immediate-mode loop. Should the owner choose 35° or 40° in D1, it is
    still useful but could be dropped (D11 (c)).
  - **Owner's choice** (2026-12-21): the synthesis: (a), debug lines over the unwalkable triangles within 20 m of the character, behind `G`, off by default.
- **D11. Trimming the scope** (answered 2026-12-21) (raised by the planner review). Twelve scope items plus D10, with a new crate,
  a renderer change to several meshes, a second camera controller and two new acceptance tests, put the milestone
  at the upper end of one pull request, like milestone 5 (whose D12 trimmed it).
  - **(a) Keep the whole scope.**
  - **(b) Draw the character as the scaled cube** (D6 (b)): no mesh ids and no capsule generator; the renderer does
    not change, and milestone 9 adds mesh ids with the cooker.
  - **(c) No debug view of unwalkable ground** (D10 (b)).
  - **(d) Both (b) and (c).**
  - **Recommendation: (a)**: what remains is what the roadmap names (`rol-sim`, the fixed step, a capsule, the
    chase camera, clicking), and the two candidates are the cheap items; (b) is the real trim if the owner wants a
    smaller pull request.
  - **Expert view**: not asked (raised by the planner review after the expert review); its views of D6 and D10 call
    D6 (b) the trim "only if the owner wants a smaller milestone" and D10 (a) "recommended if D1 is 45°".
  - **Synthesis** (the agent working with the owner, 2026-12-21): follow the drafter, (a), keep the whole scope.
    The large parts (`rol-sim`, the fixed step, the chase camera, the click) are what the roadmap names and cannot
    be trimmed; the two candidates are small, and both pay off here: the capsule is the mesh-id step milestone 9
    needs anyway and the debug lines make the slope rule visible. Milestone 5, of a similar size, was delivered in
    one pull request. If the owner prefers a shorter milestone, (b) is the only trim worth making.
  - **Owner's choice** (2026-12-21): the synthesis: (a), keep the whole scope.

## Acceptance criteria

Each criterion is tagged with how it is verified (`docs/milestones/README.md`). The milestone is done when
`cargo xtask check` and `cargo xtask accept` pass and the owner ticked the `[owner]` items.

- After a scripted walk to a point on a slope, seen from the character view, the capsule is drawn where the
  simulation says it is: the pixels at the projections of points on its axis, from just above its base to just
  below its top, show the capsule's color (lit), and its base stands on the ground (`height(x, z)` there).
  `[accept: acceptance_character_stands_on_the_ground]`
- After a scripted walk that leaves a hill between the character and where the camera would be, the chase camera
  has moved closer: the aim point projects to the image's center, and the center pixel shows the capsule, not the
  terrain. `[accept: acceptance_chase_camera_sees_past_the_hill]`
- Milestones 3 to 5's acceptance tests still pass, unchanged (or, for the overview's terrain tests, skipping only
  the capsule's pixels, by design, D5): `[accept: acceptance_axes_are_drawn]`,
  `[accept: acceptance_boxes_surround_the_cubes]`, `[accept: acceptance_debug_text_is_drawn]`,
  `[accept: acceptance_msaa_smooths_edges]`, `[accept: acceptance_far_view_renders_the_far_cube]`,
  `[accept: acceptance_capture_is_the_same_every_run]`, `[accept: acceptance_depth_cuts_at_the_ground]`,
  `[accept: acceptance_texture_is_upright]`, `[accept: acceptance_srgb_texture_is_decoded]`,
  `[accept: acceptance_mipmaps_smooth_the_distant_ground]`, `[accept: acceptance_terrain_matches_the_ground_query]`,
  `[accept: acceptance_terrain_shows_its_layers]`, `[accept: acceptance_terrain_is_lit_by_its_normals]`
- Walking reaches the goal in the expected number of ticks (distance over speed times the tick), stops exactly on
  it, stays on `height(x, z)` after every tick, and a new goal replaces the old one. `[check: rol-sim walking tests]`
- A tick that would end on ground steeper than the limit, or outside the cell, does not move the character and
  clears its goal (as D1 decides); a character already on steep ground can walk off it (as D8 decides); the
  distance moved per tick is the same in every direction, at the speed the movement state carries (D9).
  `[check: rol-sim slope and edge tests]`
- The same starting state and the same commands at the same ticks give the same final state, bit for bit.
  `[check: rol-sim determinism test]`
- The slope query is exact on planes, gives each triangle its own plane's slope (both triangles of a square), and
  agrees with the plane `height(x, z)` lies on. `[check: rol-world slope tests]`
- The fixed-step loop, with an integer `Duration` accumulator, steps the right number of ticks for a sequence of
  frame times, carries the remainder, caps the ticks per frame, ticks exactly every third frame of a capture, and
  the drawn position is the interpolation between the last two states at the remaining
  fraction, on the ground. `[check: fixed-step tests]`
- The chase camera keeps the aim point at the image's center, never puts its eye below `height(x, z)` plus its
  margin, and leaves no ground between the aim point and the eye, for many random positions, angles and distances
  over the test cell; it pulls in at once and goes back out at its rate. `[check: chase camera tests]`
- A release within the threshold is a click, beyond it a drag; the threshold scales with the window's scale
  factor; a drag never walks and a click never turns the camera; leaving the window cancels a press.
  `[check: click and drag tests]`
- The capsule mesh is closed, its normals point out, its triangles are counter-clockwise from outside, and it has
  the size of D3; mesh ids are given in registration order and the cube is the first. `[check: capsule mesh tests]`
- `F` cycles character, main, overview, far; `--character` and `--walk-to <x>,<z>` are parsed (and refused when
  malformed, repeated or without `--frames` and `--capture`). `[check: camera view and command-line tests]`
- The overlay shows "character: x, y, z" and the tick. `[check: overlay text test]`
- With D10 (a), the key toggles debug lines over exactly the unwalkable triangles near the character.
  `[check: unwalkable ground debug test]`
- `rol-sim` depends on none of the crates its rule in `crates/xtask/src/architecture.rs` forbids (wgpu, winit, the
  client, the protocol, the server crates and, added by this milestone, `png`). `[check: cargo xtask arch]`
- `cargo xtask check` passes on macOS, Windows and Linux lints. `[check]`
- In the window, clicking on the ground makes the character walk there smoothly, following the hills (no
  stutter at 60 Hz or on a faster display, no floating or sinking); dragging turns the camera without walking.
  `[owner]`
- Walking towards a steep slope, the character stops at its foot (or as D1 decides). `[owner]`
- Walking behind a hill, the camera moves closer instead of going into the ground or losing the character behind
  the hill, and goes back out smoothly afterwards. `[owner]`

## Tests

`cargo xtask check` (no GPU):

- `rol-sim`, walking: on flat ground, on a tilted plane and diagonally, a goal 10.1 m away (not a multiple of one
  tick's move, so rounding cannot add a tick) is reached in exactly `ceil(10.1 / (speed × tick))` ticks and the final position is the goal; after every tick the height equals
  `height(x, z)`; a new goal mid-walk replaces the old one; a goal at the current position does not move; stepping
  without a goal changes nothing.
- `rol-sim`, slope and edges: on a heightmap with a ramp steeper than the limit, a walk up the ramp stops before
  its first steep triangle with the goal cleared (and down it too, if D1 says both ways); a ramp just under the
  limit is climbed; a goal outside the cell, or a walk towards the edge, stops at the last tick inside; a
  character placed on a steep triangle walks off it and, with D8 (c), cannot go higher on it; the horizontal
  distance per tick is speed × tick in 16 directions, diagonals included, within a tolerance of a few ulps (the
  normalized direction is rounded, so exact equality would test the rounding, not the rule); two movement states with different speeds (D9 (a)) move by their own speeds.
- `rol-sim`, determinism: a seeded sequence of goals at given ticks over the test cell's shape (a seeded random
  heightmap, from a small hash of its own, since milestone 5's `hash` is private to `rol-client`; `rol-sim` does
  not read the asset) gives the same final state twice, compared bit for bit.
- `rol-world`, slope: the query returns the triangle's gradient (D2's expert view); the walkable test compares
  `(dh/dx)² + (dh/dz)²` with the square of the limit's tangent, with no trigonometry; on a flat and a tilted
  heightmap the slope is exact; in a square whose two triangles differ,
  each point gets its own triangle's slope, and the face normal is perpendicular to the triangle's edges; points on
  the diagonal follow `height`'s tie rule.
- Fixed step: a sequence of frame times (shorter than a tick, several ticks, a stall longer than the cap) gives the
  expected ticks and remainder; `alpha` is the remainder over the tick; the drawn position is between the two
  states and its height is `height(x, z)`; with the captures' frame step (16 666 667 ns) a tick falls exactly on
  frames 3, 6, 9... over 600 frames; the accumulator is a `Duration`; a walk command is applied at the start of the next tick,
  tagged with its number.
- Chase camera: a seeded test over the test cell's real heights (the committed heightmap, as milestone 5's tests
  read it) places the character and the camera at many random positions, yaws, pitches and distances: the eye is
  never below `height(x, z)` plus the margin where it is over the cell, the raycast from the aim point to the eye finds no ground, and the
  aim point projects to the image's center; on flat ground nothing is pulled in; with a wall of ground behind the
  character the distance drops at once and, once clear, grows back at the rate; zoom and pitch are clamped to D3's
  range.
- Click and drag: release at the press position and within the threshold is a click; beyond it, or after the
  cursor went beyond and came back, a drag; the threshold doubles at scale factor 2; a click within the threshold
  leaves the camera unchanged, and a drag turns it by the whole movement since the press; press, leave the window,
  release is not a click; the goal is the ground point of the press.
- Capsule mesh: every triangle's normal (from its winding) points away from the axis; the mesh is closed (every
  edge shared by exactly two triangles); its height and radius are D3's; vertex normals are unit and point out.
  Mesh registration: the cube is mesh 0 and the capsule the next; every scene object names a registered mesh;
  each mesh's bounding box is the box of its vertices (the cube's equals the old `cube_bounds`, the capsule's is
  0.7 × 1.8 × 0.7 m with its base at the origin).
- Scene: the spawn point is on the flat area at height 0, inside the cell, and outside the main view's default
  frustum (its projection falls outside the image or behind the eye).
- Command line: `--character` like `--far` and `--overview` (conflicting views refused); `--walk-to 10,-5` parsed,
  malformed values (`10`, `a,b`, `NaN,0`) refused with a descriptive error; both need `--frames` and `--capture`.
- Overlay: `write_overlay` includes "character: x, y, z" and the tick.
- Unwalkable ground (D10 (a)): on a small heightmap with known steep triangles, the debug lines cover exactly those
  within the radius, and none while the key is off.
- Architecture: the `rol-sim` crate exists, so its rule is checked, `png` included; CONVENTIONS 4 names `glam` in
  its row. Seeded tests use an inline generator (milestone 5's hash), not `rand` or `proptest`, which would be new
  dependencies.

`cargo xtask accept` (GPU; each renders offscreen at a fixed frame and size, like milestones 3 to 5):

- `acceptance_character_stands_on_the_ground` (character view, `--walk-to` a point on a slope of the test cell,
  enough frames to arrive): the final position read from the capture equals the simulation's goal and is on
  `height(x, z)`; the pixels at the projections of points on the capsule's axis show the capsule's lit color within
  a tolerance.
- `acceptance_chase_camera_sees_past_the_hill` (character view, a walk chosen so a hill of the test cell lies
  between the aim point and the wanted eye at the default yaw and distance): the camera's distance is shorter than
  the wanted one, the center pixel shows the capsule, not a terrain layer.
- **Changed by design, only if needed** (D5): the overview's terrain tests skip the pixels inside the capsule's
  projected bounds, if the spawn point does not already keep it away from every sampled pixel.

## New concepts

The fixed time step and the accumulator ("fix your timestep"): why the simulation advances in ticks of 50 ms
whatever the screen's rate, and why a frame may run zero, one or several ticks; the "spiral of death" and the cap
on ticks per frame; interpolating between the last two states, and why it shows the character up to one tick
behind the simulation; determinism and why a rule may not read the clock; a functional core (pure functions over
plain data) shared by the client and the server, against a rich domain model (the server's, milestone 12);
kinematic movement following the ground against physics (gravity, forces); the slope of a triangle from its
normal (the angle between the normal and +Y: `cos θ = n.y`), comparing a gradient with a tangent to avoid
trigonometry where client and server must agree, and the flat normal against the smoothed one; telling
a click from a drag with a threshold in logical pixels, and why a click acts on release; a chase camera: an orbit
around an aim point that moves, pulled in by a ray against the ground raised by a margin and eased back out, the
eye always on the line through the aim point; why the near plane's corners need a margin from the ground; commands
tagged with their tick, the seed of replays and prediction; why time is accumulated as an integer `Duration`; building a capsule mesh (a cylinder and two half-spheres, normals and winding);
registering meshes by id, the step from one hard-coded cube to many meshes.

## Notes for the plan

Questions for later milestones and notes for later specs, moved into `docs/PLAN.md` by this milestone's pull
request.

- **Note for milestone 7 (streaming cells)**: walking across a cell's border needs a region-level height and slope
  query (the cell's `height` is closed on its edges today; a half-open interval between cells is already noted),
  and the chase camera's ray needs the region-level raycast already noted there. `rol-sim`'s step takes a
  `&Heightmap`; its calls to the height and slope queries are gathered in one private function, so the swap is in
  one place.
- **Note for milestone 13 (authoritative movement)**: the client steps `rol-sim` at the server's 20 ticks per
  second and draws one tick behind by interpolation; prediction then replays the unacknowledged commands from the
  server's state with the same functions. The movement command sent is the `move_goal` (PLAN 2: "movement sent as
  intent, not position"); the server checks the goal is on the ground and walkable with the same rule (D1, D2).
  From the expert review: the policy of dropping time beyond the cap becomes resynchronizing with the server's
  tick; decide whether the authoritative state is quantized every tick; measure the click-to-movement latency
  (release, plus up to one tick, plus one tick of interpolation: up to about 200 ms). **Open question (bandwidth)**:
  since movement is a pure function of (position, goal, starting tick, ground), the server could send "walks from P
  to G at tick T" events and remote clients simulate them with `rol-sim`, as ROSE does, which may cut bandwidth
  well below snapshots at 10 to 20 Hz, important for the ~10 KB/s per player target.
- **Note for milestone 14 (combat and AI)**: the A* grid over the heightmap marks blocked squares with the same
  slope rule as `rol-sim` (D1, D2), so monsters and players agree on where one can walk; a square is blocked if
  either of its triangles is steep, more conservative than the player, which is acceptable. The game interface must
  take a click before it becomes a walk. Open question: do players get pathfinding too (clicking behind a cliff
  walks around it), or do they keep walking straight and stopping?
- **Note for milestone 15 (character)**: the capsule is replaced by the skinned character; the head height the
  camera aims at comes from the skeleton; facing and turning (the server sends angles, PLAN 3) start there; the
  provisional numbers of D3 are revisited with the character's proportions (`DESIGN.md`, section 14); hide or fade
  the character when the camera pulls in closer than about 1 m (expert review).
- **Note for milestone 17 (skills and items)**: speed buffs (for example 0.5 m per tick at 10 m/s) call for checking
  the slope along the tick's segment (the raycast's DDA, stopping exactly at the border) instead of only at its end
  point, which lets a move cut across a steep triangle's corner (expert review on D1).
- **Note for milestone 19 (editor and generation)**: the generator should align rock with the walkable limit ("rock
  means you cannot climb") and separate walkable ground from cliffs clearly; cliffs steeper than 48° need a larger
  camera margin, or a sphere instead of a ray, for the chase camera (expert review).
- **Polish (when it bothers)**: on macOS winit 0.30.13 delivers the click that focuses an inactive window
  (`accepts_first_mouse` is `true` by default), so focusing the window makes the character walk (expert review on
  D4).
