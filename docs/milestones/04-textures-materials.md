# Milestone 4: textures and materials

Status: Done (2026-12-16, PR #8)

## Goal

The scene stops being flat colors. Its objects show textures loaded from PNG files: a ground with a repeating
pattern that stays smooth into the distance (mipmaps), with a key that turns mipmaps off so the
shimmering they prevent can be seen, and a test object whose pattern shows up upright, not mirrored and in the
same colors as in an image viewer (sRGB handled correctly). What each object looks like is described by a
**material**: plain data naming a texture, a tint and how often the texture repeats, with one shader for all of
them. A missing or broken texture file shows a visible fallback pattern instead of crashing.

## Scope

1. **Texture coordinates (UVs)**: `render::Vertex` gains a `uv: [f32; 2]` attribute (`@location(2)`), and the
   2 m cube gets UVs: every face covers the whole texture, upright on the side faces and not mirrored when seen
   from outside. The UV convention is glTF's (the same as wgpu's texture coordinates): (0, 0) is the top-left of
   the image, `u` grows to the right and `v` downwards, so images load without flipping (the same reason the
   plan chose glTF's axes).
2. **Image loading** (D1, D8): `render::texture` turns PNG bytes into a CPU-side `TextureData` (width, height,
   format, pixels per mip level), the texture's counterpart of `MeshData`: plain data, testable without a GPU.
   Two separate steps: *decoding* a PNG (any color type, 8 or 16 bits, as the file has it; milestone 5 will
   want 16-bit gray heightmaps) and *turning it into a color texture* (normalized to RGBA8). The image's size
   is read from its header and a side above 4096 is refused **before** anything is allocated: the decoder's own
   limit does not cover our RGBA expansion and mip chain. Bad data (not a PNG, truncated, unsupported, too
   large) becomes a `Result` with a descriptive error, never a panic (CONVENTIONS 10). `TextureData` carries a
   **format** (`Rgba8Srgb` or `Rgba8Linear` for now; GPU-compressed BC formats are added by the cooker in
   milestone 9), and the upload computes the bytes per row from the format's block size, so compressed formats
   arrive without rewriting it (D8). Decoding PNG at run time is temporary: after milestone 9 the client reads
   cooked textures, and the PNG code serves the cooker, the tests and development. Textures have power-of-two sides for now (any other size is refused with a clear
   error): halving them for mipmaps is then always exact. Alpha is decoded but not used (everything is opaque).
   `TextureData`, decoding and mipmap generation live in their own file with no wgpu types, so moving them to
   milestone 7's loader thread or milestone 9's cooker (`rol-assets`, which may never depend on the renderer) is
   a cut and paste; only the upload to the GPU uses wgpu. (`render/image.rs`, the BMP writer, is the precedent
   for CPU-side image code in this layer.)
3. **sRGB**: color textures are marked as sRGB and uploaded as `Rgba8UnormSrgb`, so the GPU converts each texel
   to linear RGB when sampling and the lighting keeps working in linear space (PLAN 2: colors in linear RGB). A
   texture that holds data rather than colors (none yet; normal maps or masks later) is marked linear and
   uploaded as `Rgba8Unorm`.
4. **Mipmaps** (D2): every texture gets its full mip chain on the CPU (each level half the size of the previous
   one, down to 1 × 1, with a 2 × 2 box filter). For sRGB textures the averaging is done in **linear** space;
   averaging the sRGB bytes directly would make distant textures too dark. The chain is carried in f32 linear
   from level to level and quantized to 8 bits only when each level is written (re-quantizing at every level
   accumulates rounding error), and sRGB is decoded through a 256-entry table (a `powf` per channel is slow at
   our `opt-level = 1`).
5. **Sampler** (D6): one shared sampler with repeat addressing (so a texture can tile), linear filtering within
   and between mip levels (trilinear), and 16× anisotropic filtering (D6), a **parameter** given to the renderer
   when it is created (the seed of a future graphics setting), not a literal in the code. A second sampler, used only
   while the debug toggle below is on, reads level 0 only (mipmaps off): `lod_max_clamp = 0` and
   `anisotropy_clamp = 1`, because anisotropic filtering at level 0 would still average up to 16 texels and
   partly hide the shimmering the toggle is meant to show. The sampler is bound per frame in group 0 (below), so
   the toggle swaps one binding instead of every material's.
6. **Materials as data** (D3): `render::Material` holds a base color texture (by `TextureId`), a linear RGB tint that
   multiplies it, and a UV scale (how many times the texture repeats across a face). A material without a
   texture uses a built-in 1 × 1 white texture, so a flat color is just a tint. This maps onto glTF's base color
   (`baseColorTexture` × `baseColorFactor`) and the `scale` of the `KHR_texture_transform` extension (core glTF
   has no UV scale), so the cooker of milestone 9 can fill it in. The
   mesh shader samples the texture with the scaled UVs, multiplies by the tint and lights the result as today.
   The material's **data is kept apart from how it is bound**, so GPU-driven rendering (indirect draws, milestones
   9 and 10, where a material becomes an index into arrays) can replace the binding without touching materials:
   `MaterialId` and `TextureId` are opaque newtypes, not bare indices (milestone 7 turns them into handles
   without changing their users); bind groups go from what changes least to what changes most when draws are
   sorted by material: group 0 per frame (the globals as today, plus the sampler; the line pipeline shares this
   layout and simply does not use the sampler), **group 1 per material** (texture view and a small uniform with
   tint and UV scale) and **group 2 per object** (the model and normal matrices; the color moves to the
   material), so that when per-object data moves to an instance buffer group 2 simply disappears; and the
   material uniform is laid out in 16-byte blocks (tint `vec4`, UV scale, padding), so it can later become an
   element of an array in a storage buffer with the same layout. The material bind group is created by one
   reusable function, since streaming mips (milestone 7) recreates textures and rebinds them (D8).
   `MeshInstance` names its material by `MaterialId` instead of carrying a color.
7. **Registering textures and materials**: the scene holds a **material table** (a list of material
   descriptions: texture asset key, tint, UV scale), and a `MaterialId` wraps an index into that table, so the
   scene builds its `MeshInstance`s with no renderer present (as `Scene::default()` does today) and extraction
   keeps only borrowing them (CONVENTIONS 7.1, rule 1). Textures are named by
   **logical asset keys** (D5): relative strings such as `"textures/ground.png"`, not file system paths. One
   function in `app` resolves a key against the asset root (`assets/` at the workspace root, found from
   `CARGO_MANIFEST_DIR`), by splitting the key into its components and joining them with `Path::join`
   (CONVENTIONS 7: no paths built by hand); at milestone 24 only this function changes, to read from packages.
   At startup, before the first frame (D7), the `app` layer reads the texture files, decodes them, and
   registers the textures and then the materials with the renderer in table order, in one place used by both
   the window and the capture mode, so captures stay deterministic; the renderer's ids must equal the table
   indices (a test asserts it). The renderer never sees asset keys or file names; the scene never touches wgpu.
8. **Fallback texture**: a texture that fails to load (missing file, bad data) logs an error with the file name
   and the reason, and the material uses a built-in magenta and black checkerboard instead, so the problem is
   visible on screen and the client keeps running.
9. **The scene with materials** (the material table in `scene`):
   - the ground keeps its size (20 × 20 m) and gets a tiling texture with fine detail, repeating every meter or
     so: from the main view its far edge, about 20 m away at a grazing angle, already squeezes some 20 texels
     into each pixel, and zooming out to 30 m squeezes more. That is the case mipmaps exist for. The UV scale
     applies to every face, so the slab's thin sides show the texture squeezed; fine for a test slab. A larger
     ground would also fill the top-left corner behind the debug text, which has no backdrop (milestone 3's
     follow-up, still not needed while the background shows there). The ground's colors are chosen so that
     the milestone 3 color checks stay meaningful: a muted green whose lit average is clearly a different hue
     from the buried cube's, never "mostly" one channel (so it cannot pass for the red, green or blue axes) and
     never near the debug box color or white;
   - the pillar gets a **test texture**: four quadrants of known colors, one of them orange (sRGB 255, 128, 0),
     whose hue differs clearly between a correct sRGB decode (linear 1.0, 0.216, 0.0) and a wrong one (1.0,
     0.5, 0.0), so a test can tell them apart;
   - the spinning cube gets a third texture, a simple pattern (for example stripes or tiles), with a non-white
     tint, so the tint × texture multiplication is visible;
   - the buried cube and the far cube keep flat colors (a tint with the white texture), so the MSAA and
     far-view acceptance tests of milestone 3 keep checking exactly what they check today.
10. **Mipmap toggle**: the `M` key turns mipmaps off and on in the window, and the statistics overlay shows the
    current state ("mipmaps: on" / "off"). It is a debug setting carried by the `RenderFrame`, so the renderer
    still only draws data; the session and the capture path (`render_frames`) take it too, so the acceptance
    test can render both ways, and the verification mode gets a `--no-mipmaps` flag. This lets the owner see
    the shimmering (aliasing) of the distant ground without mipmaps.
11. **Assets and their licenses** (D4, D5): the texture files live in `assets/textures/` at the workspace root
    (the patterns generated by code, D4);
    `assets/README.md` lists every asset file with its source and license (CONVENTIONS 8), and a test fails when
    a file in `assets/` is missing from that list.

12. **Startup loading rule** (D7): the milestone's pull request rewrites CONVENTIONS 9 as a permanent, narrow
    rule, in the same commit as the code (CONVENTIONS 15): "Blocking on disk is allowed only before the first
    frame (startup). Once frames are running, no frame waits for disk or network; streaming and loading screens
    load on another thread."

## Out of scope

- GPU-compressed texture formats (BC, ASTC, ETC2), KTX2 and mip levels computed offline: the cooker, milestone 9
  (D8 decides only whether this milestone prepares for them).
- Loading on a thread pool, asset handles, a GPU memory budget and loading mip levels by distance: milestone 7.
- Texture blending on the terrain (splat maps): milestone 5.
- Transparency and alpha testing (alpha is decoded but ignored): alpha-tested foliage in milestone 10,
  transparent effects in milestone 16.
- Normal maps, metallic/roughness and other PBR inputs: not in the roadmap yet; the stylized look may never need
  them. Whether the game has normal maps is an open question to settle before milestone 9 (see "Notes for the
  plan").
- Texture formats other than PNG (JPEG, which glTF also allows, is the cooker's concern in milestone 9).
- Material files on disk unless D3 chooses them; a material editor (milestone 19).
- Golden-image tests (first stable renderer milestones: terrain, shadows).
- Texture memory in the statistics overlay (D9): with milestone 7's GPU memory budget.
- An `--assets` option or environment variable for the asset root (D5): when distribution needs it (milestone 24).

## Decisions needed before starting

Each decision lists the draft's options and recommendation, then the **expert view** from an independent review
by a game-engine specialist against the plan's long-term goals (the `game-architect` review, 2026-12-16), then
the **synthesis**: the recommendation of the agent working with the owner, which weighs the two with the context
of the conversation (the owner's preferences, keeping the milestone small), and finally the **owner's choice**.
The owner answered on 2026-12-16 by following the synthesis; the scope, criteria and tests are written for those
answers.

- **D1. Crate for reading images** (answered 2026-12-16) (PLAN 5, due at milestone 4). Versions checked in the crates.io index
  on 2026-12-16; none of them depends on wgpu, so they do not tie us to its version.
  - **`png` 0.18.1** (MIT OR Apache-2.0, `rust-version` 1.73): the PNG decoder of the image-rs project, the one
    `image` uses inside. Its chain: `bitflags ^2.0` (2.13.2 is already in our lock), `crc32fast ^1.2.0`
    (1.5.6, needs `cfg-if`, already in the lock), `fdeflate ^0.3.3` (0.3.7, needs `simd-adler32` 0.3.10),
    `miniz_oxide ^0.8` (0.8.9, needs `adler2` 2.0.1) and `flate2 ^1.0.35` (1.1.11, used only by the encoder;
    its default backend needs `miniz_oxide ^0.9`, so the lock would hold both miniz_oxide 0.8.9 and 0.9.1
    unless `flate2` is held at 1.1.9, the last on 0.8; holding it only in `Cargo.lock` is undone by the next
    `cargo update`, and CONVENTIONS 12 keeps `=` pins for pieces that must match exactly, so the recommendation
    is to accept the duplicate, a small crate used only when encoding). About 7 new small crates, all MIT,
    Apache-2.0, Zlib or 0BSD, all needing Rust 1.73 or older. It also encodes PNG, which D4 (a) needs to write the generated
    textures. Gives raw rows plus `Transformations::normalize_to_color8()` to expand palette, gray and 16-bit
    images; the RGBA conversion is ours (a few lines).
  - **`image` 0.25.10** with `default-features = false, features = ["png"]` (MIT OR Apache-2.0, `rust-version`
    1.88): the same `png` 0.18 chain plus `bytemuck` (already ours), `num-traits` (already in the lock),
    `byteorder-lite` 0.1.0 and, always, `moxcms ^0.8` (0.8.2, ICC color management, needs `pxfm ^0.2.1`,
    0.2.2; BSD-3-Clause OR Apache-2.0), which we would not use. Converts any input to RGBA8 for us and adds
    other formats behind features (JPEG, DDS, TGA, ...), useful for the cooker later. Its resize filters
    work on the stored sRGB bytes, so we would still write our own linear-space mipmaps.
  - **No crate**: our own decoder for a simpler format, for example uncompressed TGA or QOI (the `qoi` 0.4.1
    crate would be a dependency again). No dependency and a lot to learn, but PNG is what every image editor
    and glTF use, so a PNG reader would be needed later anyway. With this option the tests and D4 (a) would
    use our own encoder for that format instead of a PNG encoder, and the assets would not be PNG files.
  - **Recommendation: `png` 0.18.1.** It reads exactly the format we need with the smallest chain; `image`
    adds a color-management crate we would not use, and its extra formats only matter to the offline cooker
    (milestone 9), which can decide again with its own needs. Record it in PLAN 2 and the pinned versions.
  - **Expert view** (`game-architect` review, 2026-12-16): **keep `png` 0.18.1**, with two adjustments. (1) Keep
    "decode a PNG" separate from "turn it into an RGBA8 color `TextureData`": milestone 5 will likely read 16-bit
    grayscale heightmaps, the usual export of terrain tools, which `png` returns untransformed. (2) Refuse an image
    whose header declares a side above a limit (for example 4096) **before** allocating anything: the decoder's own
    64 MiB limit does not cover our RGBA expansion and mip chain (CONVENTIONS 10). Also say that decoding PNG at run
    time is temporary: after milestone 9 the client reads cooked textures, and `png` serves the cooker, the tests
    and a development mode; cheap to swap because the CPU-side texture code has no wgpu. A texture's color space
    comes from its use (base color is sRGB; normals and masks are linear), not from the file's metadata (gAMA,
    iCCP chunks): that is why `image`'s color management is dead weight. Verified: `png` 0.18.1 needs Rust 1.73;
    `image` 0.25.10 always pulls `moxcms`; `flate2` 1.1.10 and later need `miniz_oxide ^0.9`, so the duplicate
    is real, and accepting it is right (holding `flate2` back is debt that returns at the next `cargo update`).
  - **Synthesis**: follow the expert: `png` 0.18.1, the size limit before allocating, decoding separate from the RGBA8 conversion.
  - **Owner's choice** (2026-12-16): the synthesis (the expert's version).
- **D2. Where mipmaps are generated** (answered 2026-12-16).
  - **On the CPU when a texture is loaded**: a 2 × 2 box filter in linear space, in plain Rust. Testable without
    a GPU (exact numbers: a black and white sRGB checker averages to sRGB 188, not 128), deterministic, and it
    can move as it is to the cooker (milestone 9), which will run it offline. Costs CPU time at load:
    small for our 256 × 256 textures, a few milliseconds for a 2048 × 2048 one.
  - **On the GPU**: one render pass per level that draws the previous level into the next with a linear
    sampler, as in wgpu 31's official `mipmap` example (`examples/features/src/mipmap`). Fast for big textures
    and, through `Rgba8UnormSrgb` views, also averages in linear space; but it needs another pipeline and
    shader, every texture needs `RENDER_ATTACHMENT` usage, and it can only be tested with a GPU.
  - **Recommendation: on the CPU.** Testable, simple, and it moves to the cooker later; once textures arrive
    cooked with their mips, runtime generation disappears either way.
  - **Expert view**: **keep the CPU.** In a pipeline with a cooker, the mips of authored textures are always
    generated offline; generating them on the GPU at load only pays off without a cooker or for textures made at
    run time, which this project does not have. The function moves as it is to `rol-assets`, and the exact test
    (the sRGB checker giving 188) is only possible on the CPU. Two implementation notes, no new decision: carry
    the chain in **f32 linear** from level to level and quantize to 8 bits only when writing each level
    (re-quantizing at each of the 9 to 11 levels accumulates rounding error); decode sRGB with a 256-entry table,
    since our own code builds with `opt-level = 1` and a `powf` per channel on a 2048² texture is slow. A 2 × 2
    box on power-of-two sizes never crosses an edge, so it already respects repeat addressing; better filters,
    alpha coverage and normal map renormalization belong to the cooker.
  - **Synthesis**: follow the expert: the CPU, with the f32 chain and the sRGB table; it is the draft's choice with better details.
  - **Owner's choice** (2026-12-16): the synthesis (CPU, f32 chain, sRGB table).
- **D3. How materials are described** (answered 2026-12-16).
  - **As Rust values in the scene** (a table in `scene` of materials: texture file, tint, UV scale), registered
    with the renderer at startup. No new dependency and no new file format to version.
  - **As a file on disk** (for example RON, `ron` 0.12.3, `rust-version` 1.64, needing `serde ^1.0.193` (1.0.230
    in our lock, but new to `rol-client`), `serde_derive`, `bitflags ^2.1` (2.13.2 in our lock), `typeid`,
    `unicode-ident`). Editable without recompiling, but it is a new file format (version and loading test,
    CONVENTIONS 8) and it settles the data format question of PLAN 5, due at milestone 14, ahead of time.
  - **A small format of our own** (plain text, no dependency): one more format to parse, version and maintain.
  - **Recommendation: Rust values in the scene.** "As data" here means one shader and plain values per
    material, never a code path per material. Material files arrive with the cooker (milestone 9, materials
    read from glTF) and the data tables (milestone 14).
  - **Expert view**: **keep Rust values for the format, but the question that matters is another one: separate
    the material's data from how it is bound.** Bind groups per material will be replaced when indirect draws and
    GPU culling arrive (PLAN 2, "World and LOD"): an indirect draw cannot switch bind groups between instances,
    so a material must become an index (parameters in a storage buffer, textures in a texture array or a binding
    array, "bindless"). That move is cheap **if** this milestone does three small things: (1) `MaterialId` and
    `TextureId` as opaque newtypes, not bare indices spread around, so milestone 7 turns them into handles
    without touching their users; (2) the bind group order frame = 0, **material = 1, object = 2**, from what
    changes least to what changes most when draws are sorted by material, so that when per-object data moves to
    an instance buffer (milestone 9) group 2 simply disappears with no renumbering (in wgpu the speed gain is
    small; the gain is a clean migration); (3) the material uniform laid out in 16-byte blocks (tint `vec4`, UV
    scale, padding), so it can later become an element of an array in a storage buffer with the same layout.
    Correction to the draft: a UV scale is not part of core glTF; it comes from the extension
    `KHR_texture_transform` (which adds `offset`, `rotation` and `scale` to a texture reference, and is what
    Blender exports); verified in the extension's specification.
  - **Synthesis**: follow the expert: Rust values for the format, plus opaque ids, the material bind group before the object's, and a 16-byte uniform. The most valuable adjustment of the review: it prepares GPU-driven rendering at no cost now.
  - **Owner's choice** (2026-12-16): the synthesis (the expert's version).
- **D4. Where the first textures come from** (answered 2026-12-16) (CONVENTIONS 8: original content, source and license of
  every asset recorded; PLAN 6: avoid building on third-party assets).
  - **(a) Generated by code in the repository**: a deterministic generator (in `rol-client`'s tests) draws small
    stylized patterns (256 × 256: the four-quadrant test texture, a ground pattern, a pattern for the spinning
    cube) and writes them as PNG with the encoder of the D1 crate (`png` and `image` both have one). The files
    are committed. An `#[ignore]`d test rewrites them when the generator changes (run by hand with
    `cargo test -p rol-client <name> -- --ignored`; `xtask` cannot do it, since it uses only the standard
    library), and a normal test checks that the committed files **decode** to the generator's pixels (not the
    same bytes: a new version of the compressor may write different bytes for the same pixels). Original,
    ours, reproducible; simple-looking.
  - **(b) Drawn by the owner** in an image editor: original and the owner's style; takes the owner's time.
  - **(c) CC0 libraries** (ambientCG, Poly Haven): free of rights and good-looking, but third-party, usually
    photographic (not stylized) and large (1K to 8K).
  - **Recommendation: (a)**, recorded in `assets/README.md` as "generated by `<test name>`, license: the
    project's". The look of the game is decided later (PLAN 5, "art style and source of assets", before
    milestone 15); these are test patterns, not the game's art.
  - **Expert view**: **keep (a).** Original and reproducible, and it exercises the real file loading path. These
    are test patterns, not the game's art, and the art style is rightly left for before milestone 15. Keep the
    sizes powers of two and at least 4 × 4: that already matches the 4 × 4 blocks of GPU-compressed formats (D8).
  - **Synthesis**: (a); the draft and the expert agree.
  - **Owner's choice** (2026-12-16): (a).
- **D5. How the client finds asset files** (answered 2026-12-16) (three platforms: paths built with `std::path`).
  - **A path fixed at compile time**: `assets/` at the workspace root, found from `CARGO_MANIFEST_DIR`. Works
    with `cargo run` and `cargo test` from any directory, on every platform; a moved binary would not find
    them, which only matters for distribution (milestone 24, the launcher).
  - **Next to the executable or in the current directory**: what a shipped game does; with `cargo run` the
    executable is in `target/`, so development would need copying or a flag.
  - **Embedded in the binary** (`include_bytes!`): nothing to find and no disk reads, but every texture change
    rebuilds the client, the binary grows with the content, and the loading path a real game needs (and its
    errors, scope item 8) is never exercised.
  - **Recommendation: the compile-time path** for now, revisited at milestone 24.
  - **Expert view**: **reframe.** The compile-time path is fine as a fallback, but the decision that matters is
    **what the scene stores to name an asset**. If the material table stores file paths, every later milestone
    touches it (milestone 7: handles and a loader; milestone 9: cooked data by id; milestone 24: versioned
    packages, where an asset is a package entry, not a file). Proposal, about 20 lines: the scene data holds a
    **logical asset key**, a relative string such as `"textures/ground.png"`; **one** function in `app` resolves
    a key against an **asset root**, taken from `--assets <dir>` or an environment variable, and falling back to
    `assets/` at the workspace root (from `CARGO_MANIFEST_DIR`). At milestone 24 only that function changes, to
    read from a package; no loader changes. A logical key is not a file system path: it is resolved by splitting
    it into components and joining them with `Path::join`, which keeps CONVENTIONS 7 ("no paths built by hand
    with `/`"). Agrees with dropping `include_bytes!`, for the reason given (the error path would never run).
  - **Synthesis**: follow the expert's reframing in a leaner form: logical asset keys resolved by one function, but with the root fixed for now (no `--assets` option and no environment variable: nobody needs them yet; they arrive when distribution does, milestone 24). The part that matters, the logical key, is in place.
  - **Owner's choice** (2026-12-16): the synthesis (logical keys, fixed root for now).
- **D6. Anisotropic filtering** (answered 2026-12-16). Mipmaps alone blur surfaces seen at a grazing angle (the far ground)
  more than needed, because a pixel there covers a long, thin area of the texture; anisotropic filtering takes
  several samples along that area. In wgpu 31 it is `SamplerDescriptor::anisotropy_clamp` (1 to 16; anything
  above 1 requires linear filters everywhere). wgpu enables it on Metal and DX12, and on Vulkan when the device
  reports `samplerAnisotropy` (desktop GPUs do); where it is missing, wgpu silently uses 1, so no feature check
  is needed. The cost is a little more texture bandwidth.
  - Options: off (1), 4, 8 or 16.
  - **Recommendation: 16**, the usual choice on desktop GPUs; the mipmap toggle still shows mipmaps' effect
    (its sampler turns anisotropy off, scope item 5), and a later graphics-quality setting (PLAN 4, "research
    and polish") can lower it.
  - **Expert view**: **keep 16, but as a parameter**, passed when the renderer is created (the seed of a future
    graphics setting), not a literal. The cost grows with the number of samples per pixel, which matters on the
    weakest machine (an integrated M1): textures stay uncompressed RGBA8 (4 bytes per texel) until milestone 9,
    and in milestone 5 every terrain layer multiplies the cost; measure it in the stress scene when it exists.
    The debug sampler with `anisotropy_clamp = 1` is right. Verified in wgpu 31: a value above 1 requires linear
    min, mag and mipmap filters (an error otherwise); `wgpu-core` silently uses 1 without the
    `ANISOTROPIC_FILTERING` downlevel flag; Metal applies up to 16 always.
  - **Synthesis**: follow the expert: 16, as a renderer parameter.
  - **Owner's choice** (2026-12-16): the synthesis (16, as a parameter).
- **D7. Reading the texture files before the first frame** (answered 2026-12-16). CONVENTIONS 9 says "no disk or network reads
  on the frame thread; loading happens on another thread", with no exception. In the window, the session (and
  so the renderer) is created inside winit's `resumed` callback on the main thread, which is the frame thread.
  - **(a) Allow a one-time load before the first frame until milestone 7**: the files are read and decoded once
    at startup, before any frame is drawn, so no frame ever waits for the disk. The milestone's pull request
    amends CONVENTIONS 9 to say so ("no disk reads while frames are running; a one-time load before the first
    frame is allowed until streaming arrives in milestone 7"), in the same commit as the code (CONVENTIONS 15).
    Simple; startup takes a few milliseconds longer with our small textures.
  - **(b) Load on a `std::thread` from the start**: objects draw with the white or fallback texture until their
    texture arrives, then switch. Follows the rule as written and previews milestone 7, but adds a channel,
    a "not loaded yet" state and a pop-in on screen, and makes captures depend on timing unless they wait.
  - **Recommendation: (a)**; milestone 7 brings the thread pool, asset handles and the loading states that make
    (b) worthwhile.
  - **Expert view**: **keep (a), with a permanent rule instead of a temporary exception.** (b) now would be
    complexity with no return (pop-in, loading states, captures that depend on timing). But loading before the
    first frame does **not** disappear at milestone 7: the configuration file and graphics options (PLAN 3, "Game
    interface"), the fonts and first UI, the minimum fallback assets all load at startup. A temporary exception in
    a normative document rots. Suggested permanent, narrow wording for CONVENTIONS 9: "Blocking on disk is allowed
    only before the first frame (startup). Once frames are running, no frame waits for disk or network;
    streaming and loading screens load on another thread." Read the files in `app`, in one place used by both the
    window and the capture mode, so captures stay deterministic.
  - **Synthesis**: follow the expert: (a) with a permanent, narrow rule instead of a temporary exception; startup loading does not disappear at milestone 7.
  - **Owner's choice** (2026-12-16): the synthesis ((a), permanent rule; scope item 12).
- **D8. Prepare for GPU-compressed textures now** (answered 2026-12-16) (not in the first draft; raised by the expert review).
  Textures that stay compressed in GPU memory are what makes a big streamed world fit a memory budget: a
  2048 × 2048 texture with its mips takes about 21 MiB as RGBA8 and about 5.3 MiB as BC7. Verified in wgpu 31:
  Metal enables `TEXTURE_COMPRESSION_BC` on every macOS machine (Apple Silicon and Intel), and desktop DX12 and
  Vulkan have it too, so one family of formats (BC) serves all three platforms; ASTC would only matter for iOS,
  and Basis Universal (one file for web, mobile and desktop) brings a C++ crate. The formats themselves are
  encoded offline by the cooker (milestone 9). The question here is only whether this milestone prepares for
  them.
  - **(a) Prepare now** (expert): `TextureData` carries a format enum (`Rgba8Srgb`, `Rgba8Linear`; BC formats added
    in milestone 9), the upload computes bytes per row from the format's block size, and the material bind group
    is created by a reusable function (streaming mips in milestone 7 recreates textures and rebinds them: wgpu 31
    has no sparse textures). A few dozen lines; BC then arrives without rewriting the upload.
  - **(b) Nothing now**: milestone 9 adds formats and changes the upload when it needs to.
  - **Expert view**: **(a)**; the cost is small now and the rewrite later touches code that will have grown.
  - **Synthesis**: follow the expert: (a), prepare now; a format enum and the upload by block size are cheap, and BC works on all three targets.
  - **Owner's choice** (2026-12-16): the synthesis ((a)).
- **D9. Texture memory in the statistics overlay** (answered 2026-12-16) (raised by the expert review). A line such as
  "textures: 5, 1.4 MiB", about 10 lines and a test.
  - **(a) Yes**: the visible precursor of milestone 7's GPU memory budget, in line with the project's habit of
    measuring before optimizing.
  - **(b) Not now**: keep the milestone minimal; the budget and its display arrive with milestone 7.
  - **Expert view**: optional, the owner's call.
  - **Synthesis**: (b), not now: useful, but not this milestone's goal, and the expert called it optional; it comes naturally with milestone 7's memory budget. Keeping the milestone focused.
  - **Owner's choice** (2026-12-16): the synthesis ((b)).

## Notes for the plan

Raised by the expert review; not decisions of this milestone. The milestone's pull request adds the open
questions to `docs/PLAN.md`, section 5 (this spec's pull request only changes the spec), and the notes go to the
specs of the milestones named.

- **Open question for milestone 9: GPU-compressed formats and their container.** Leaning: BC7 for colors (sRGB),
  BC5 for normal maps, BC4 for masks and heights, encoded offline by the cooker, in KTX2 or a container of our
  own. Candidate encoders seen in the crates.io index (not evaluated): `intel_tex_2` 0.5.0, `texpresso` 2.0.2;
  `basis-universal` 0.3.1 brings a C++ build.
- **Open question for milestone 9: where the cooked format's types live.** `rol-client` may not depend on
  `rol-assets` (CONVENTIONS 4), yet the client reads what the cooker writes: either the client depends on
  `rol-assets` with the heavy encoders behind a feature, or a small crate holds only the format, the way
  `rol-protocol` does for the network. Moving the mip generator to the cooker is a cut and paste; the
  `TextureData` type is needed by both sides.
- **Open question, before milestone 9: normal maps and the material model.** Having normal maps changes the
  cooked vertex format (tangents, MikkTSpace in the cooker) and the cooked material, both defined in milestone 9;
  deciding after the cooker means re-cooking everything.
- **Open question for milestones 9 and 10: how materials are bound for GPU-driven rendering.** Texture arrays
  (`texture_2d_array`) work everywhere; binding arrays ("bindless") exist on all three wgpu 31 backends, on Metal
  with MSL 3.0 and Tier 2 argument buffers, which Apple Silicon has.
- **Note for milestone 5 (terrain)**: the terrain gets its own shader (layers in a `texture_2d_array` of equal size
  and format, a linear splat map, UVs from world position, perhaps triplanar on slopes); do not stretch this
  milestone's `Material` to cover it, which is for props.
- **Note for milestone 7 (streaming)**: wgpu 31 has no sparse textures, so streaming a mip means recreating the
  texture with more (or fewer) levels and copying the existing ones (`copy_texture_to_texture`), or only
  limiting sampling with a view's `base_mip_level`; either way the material's bind group is rebuilt. Cooked
  storage should make each level addressable on its own, smallest first, as KTX2 does.
- **Note for milestone 10 (foliage)**: with the 4× MSAA already in place, alpha-to-coverage is the way to draw
  alpha-tested foliage; its mips must preserve alpha coverage, which is the cooker's job.
- Virtual texturing: ignored, research only; the color of distant terrain (milestone 8) is solved with a
  low-resolution color texture per cell, baked offline.

## Acceptance criteria

Each criterion is tagged with how it is verified (`docs/milestones/README.md`). The milestone is done when
`cargo xtask check` and `cargo xtask accept` pass and the owner ticked the `[owner]` items.

- The test texture on the pillar is upright and not mirrored: each quadrant's color is found where it belongs on
  the face that looks most towards the camera. `[accept: acceptance_texture_is_upright]`
- The test texture's orange quadrant renders with the hue of linear (1.0, 0.216, 0.0), the correct sRGB
  decode, and not of (1.0, 0.5, 0.0). `[accept: acceptance_srgb_texture_is_decoded]`
- With mipmaps, neighboring pixels over the far part of the ground differ at least 3 times less than with
  mipmaps off (the toggle): the pixel-to-pixel noise of aliasing is gone.
  `[accept: acceptance_mipmaps_smooth_the_distant_ground]`
- The buried cube still shows above the ground line, and below it the pixel looks like the ground's lit
  average color. `[accept: acceptance_depth_cuts_at_the_ground]` (rewritten by design for the textured
  ground, see Tests)
- The buried cube and the far cube keep their flat colors, so milestone 3's MSAA and far-view acceptance tests
  still pass unchanged. `[accept: acceptance_msaa_smooths_edges]`,
  `[accept: acceptance_far_view_renders_the_far_cube]`
- PNG files of every color type decode to the expected RGBA8 pixels; bad data, and an image whose header
  declares a side above 4096, return a descriptive error before anything large is allocated.
  `[check: texture decoding tests]`
- A texture's format gives the upload its bytes per row (by block size). `[check: texture format tests]`
- Asset keys resolve to paths under the asset root, built from their components; a key that tries to leave the
  root (`..`) or is absolute is refused. `[check: asset key tests]`
- Mipmaps are averaged in linear space and the chain has the right sizes. `[check: mipmap tests]`
- A texture that cannot be loaded is replaced by the fallback checkerboard, with an error in the log.
  `[check: fallback texture tests]`
- The cube's UVs cover each face, upright and not mirrored from outside. `[check: cube UV tests]`
- The vertex and the material uniform match their WGSL twins; the new shader code passes the naga validation.
  `[check: layout and shader tests]`
- A material's tint and UV scale reach its uniform, and a material without a texture uses the white texture.
  `[check: material tests]`
- The scene's material ids are the indices of its material table, every object's material exists, and
  registering the table with the renderer returns the same ids. `[check: scene material tests]`
- The ground's texture keeps the milestone 3 color checks meaningful: its colors are never "mostly" one
  channel, never near the debug box color or white, and its lit average has a different hue from the buried
  cube's. `[check: ground palette test]`
- The statistics overlay shows whether mipmaps are on or off. `[check: overlay text test]`
- Every file in `assets/` is listed in `assets/README.md` with its source and license.
  `[check: asset list test]`
- `cargo xtask check` passes on macOS, Windows and Linux lints. `[check]`
- In the window, the distant ground stays smooth while the camera moves, and pressing `M` shows it shimmering
  without mipmaps. `[owner]` (judging motion)
- The textures look the same as their PNG files in an image viewer: not washed out, not too dark. `[owner]`

## Tests

`cargo xtask check` (no GPU):

- Decoding: small PNGs built in the test (with the `png` encoder) in RGBA, RGB, gray, gray with alpha, palette
  and 16-bit decode to the expected pixels, and turn into the expected RGBA8 color texture; empty, truncated or
  non-PNG bytes, non-power-of-two sizes and a header declaring a side above 4096 return errors that name the
  problem (the last one without decoding the pixels).
- Formats: `Rgba8Srgb` and `Rgba8Linear` give 4 bytes per texel and the right bytes per row for each mip level.
- Asset keys: `"textures/ground.png"` resolves to `<root>/textures/ground.png` on every platform; keys with `..`,
  an absolute path or an empty component are refused.
- Mipmaps: a 256 × 256 texture has 9 levels, the last 1 × 1; a uniform texture keeps its color at every level;
  a black and white sRGB checker gives sRGB 188 (linear 0.5) at the next level, not 128; a linear texture is
  averaged directly; the sRGB table matches the exact sRGB decode for all 256 values; carrying the chain in f32
  keeps a slow gradient within one step of the exact average at the last levels.
- Fallback: loading a missing file or bad bytes yields the fallback checkerboard and an error that names the
  file.
- Cube UVs: every face's UVs span 0 to 1; on each face, `u` grows along the face's right and `v` along its
  down, as seen from outside (the side faces' `v` points to -Y).
- Layouts: the vertex attributes match `mesh.wgsl` (`assert_vertex_inputs_match`); the material uniform
  matches its WGSL struct (`assert_layout_matches`); `object_layout_matches_wgsl` follows the color moving out
  of the object uniform.
- Materials: building a material's uniform carries its tint and UV scale; a material with no texture binds the
  white texture.
- Scene: every material refers to a texture file in `assets/textures/` or to none; every object's material id
  is an index of the table; registering the table returns ids equal to the indices (the renderer keeps its id
  bookkeeping in a small plain-data registry, separate from the GPU resources, so this is tested without a
  GPU).
- Ground palette: every texel of the ground texture fails `mostly(...)` for red, green and blue, is far from
  `BOX_COLOR` and white, and the texture's average, lit as the main view lights the ground, has a hue
  clearly different from `BURIED_CUBE_COLOR`.
- Overlay: `write_overlay` includes "mipmaps: on" or "mipmaps: off".
- Assets: every file under `assets/` appears in `assets/README.md` with a source and a license; with D4 (a), the
  committed textures decode to their generator's pixels.
- **Changed by design**: `vertex_is_tightly_packed` (`render/mesh.rs`) now expects 32 bytes with the UV at
  offset 24, because the vertex gains a UV. `object_layout_matches_wgsl` and
  `normal_matrix_keeps_normals_perpendicular_under_non_uniform_scale` (`render/renderer.rs`) follow the color
  leaving the object uniform (a mechanical change, same behavior). The mesh pipeline's bind groups are
  renumbered (material 1, object 2, D3); the layout tests compare structs by name, so they are not affected.

`cargo xtask accept` (GPU; each renders the scene offscreen at a fixed frame and size and checks pixels at
projected world points, like milestone 3's):

- `acceptance_texture_is_upright`: on the pillar's face that looks most towards the camera, the points at the
  centers of the four quadrants show the four quadrant colors in their places (hue compared, since the light
  changes brightness).
- `acceptance_srgb_texture_is_decoded`: the orange quadrant's pixels have the hue of linear (1.0, 0.216, 0.0),
  and not the hue of (1.0, 0.5, 0.0).
- `acceptance_mipmaps_smooth_the_distant_ground`: renders the same frame with mipmaps on and off; over the
  visible ground points farther than about 15 m from the camera (away from the objects), the average difference
  between neighboring pixels is at least 3 times smaller with mipmaps on.
- **Changed by design**: `acceptance_depth_cuts_at_the_ground` checks that just below the ground line the pixel
  `looks_like` the ground texture's average color times its tint (at that distance the texture is
  mip-filtered, so the pixel is close to its average), and above it still `looks_like` the buried cube's
  color; before, it compared with the old flat ground color. The check stays positive, so it is not weaker.
  The other milestone 3 acceptance tests are unchanged; the ground palette test above keeps
  `acceptance_axes_are_drawn` and `acceptance_boxes_surround_the_cubes` from passing on ground texels.

## New concepts

Textures and texels; UV (texture) coordinates and the glTF convention; the PNG format (lossless, compressed
rows, chunks); uploading a texture (`queue.write_texture`, bytes per row) compared with reading one back;
samplers: nearest and linear filtering, magnification and minification, repeat and clamp addressing;
aliasing and moiré when a texture is minified; mipmaps: the chain, how the GPU picks a level from screen-space
derivatives, trilinear filtering; anisotropic filtering at grazing angles; sRGB as a transfer function, why
color images are stored in sRGB, sRGB texture formats that decode in hardware, and why averaging must happen in
linear space; why power-of-two sizes make mipmaps simple; textures and samplers in bind groups (a third
group, per material) and why switching bind groups between draws has a cost; materials as data (what a surface
is made of, separate from its shape), the tint as glTF's base color factor; fallback assets that make errors
visible; where assets come from and why each records its source and license; generated assets that are
reproducible from code (if D4 (a) is chosen).
