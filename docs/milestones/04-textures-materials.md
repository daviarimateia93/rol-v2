# Milestone 4: textures and materials

Status: Draft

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
2. **Image loading** (D1): `render::texture` decodes PNG bytes into a CPU-side `TextureData` (width, height,
   color space, RGBA8 pixels per mip level), the texture's counterpart of `MeshData`: plain data, testable
   without a GPU. Any PNG color type (gray, gray with alpha, RGB, RGBA, palette; 8 or 16 bits) is normalized to
   RGBA8. Bad data (not a PNG, truncated, unsupported) becomes a `Result` with a descriptive error, never a
   panic (CONVENTIONS 10). Textures have power-of-two sides for now (any other size is refused with a clear
   error): halving them for mipmaps is then always exact. Alpha is decoded but not used (everything is opaque).
   `TextureData`, decoding and mipmap generation live in their own file with no wgpu types, so moving them to
   milestone 7's loader thread or milestone 9's cooker (`rol-assets`, which may never depend on the renderer) is
   a cut and paste; only the upload to the GPU uses wgpu. (`render/image.rs`, the BMP writer, is the precedent
   for CPU-side image code in this layer.)
3. **sRGB**: color textures are marked as sRGB and uploaded as `Rgba8UnormSrgb`, so the GPU converts each texel
   to linear RGB when sampling and the lighting keeps working in linear space (PLAN 2: colors in linear RGB). A
   texture that holds data rather than colors (none yet; normal maps or masks later) is marked linear and
   uploaded as `Rgba8Unorm`.
4. **Mipmaps** (D2): every texture gets its full mip chain (each level half the size of the previous one, down
   to 1 × 1). For sRGB textures the averaging is done in **linear** space (decode, average, encode again);
   averaging the sRGB bytes directly would make distant textures too dark.
5. **Sampler** (D6): one shared sampler with repeat addressing (so a texture can tile), linear filtering within
   and between mip levels (trilinear), and the anisotropic filtering chosen in D6. A second sampler, used only
   while the debug toggle below is on, reads level 0 only (mipmaps off): `lod_max_clamp = 0` and
   `anisotropy_clamp = 1`, because anisotropic filtering at level 0 would still average up to 16 texels and
   partly hide the shimmering the toggle is meant to show. The sampler is bound per frame in group 0 (below), so
   the toggle swaps one binding instead of every material's.
6. **Materials as data** (D3): `render::Material` holds a base color texture (by id), a linear RGB tint that
   multiplies it, and a UV scale (how many times the texture repeats across a face). A material without a
   texture uses a built-in 1 × 1 white texture, so a flat color is just a tint. This maps onto glTF's base color
   (`baseColorTexture` × `baseColorFactor`) and texture scale, so the cooker of milestone 9 can fill it in. The
   mesh shader samples the texture with the scaled UVs, multiplies by the tint and lights the result as today.
   Bind groups: group 0 per frame (the globals as today, plus the sampler; the line pipeline shares this
   layout and simply does not use the sampler), group 1 per object (the model and normal matrices; the color
   moves to the material), group 2 per material (texture view and a small uniform with tint and UV scale).
   `MeshInstance` names its material by id instead of carrying a color.
7. **Registering textures and materials**: the scene holds a **material table** (a list of material
   descriptions: texture file, tint, UV scale), and a `MaterialId` is simply an index into that table, so the
   scene builds its `MeshInstance`s with no renderer present (as `Scene::default()` does today) and extraction
   keeps only borrowing them (CONVENTIONS 7.1, rule 1). At startup, before the first frame, the `app` layer
   reads the texture files (D5), decodes them, and registers the textures and then the materials with the
   renderer in table order; the renderer's ids must equal the table indices (a test asserts it). The renderer
   never sees file names; the scene never touches wgpu. When and on which thread the files are read is D7.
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
11. **Assets and their licenses** (D4, D5): the texture files live in `assets/textures/` at the workspace root;
    `assets/README.md` lists every asset file with its source and license (CONVENTIONS 8), and a test fails when
    a file in `assets/` is missing from that list.

## Out of scope

- GPU-compressed texture formats (BC, ASTC, ETC2), KTX2 and mip levels computed offline: the cooker, milestone 9.
- Loading on a thread pool, asset handles, a GPU memory budget and loading mip levels by distance: milestone 7.
- Texture blending on the terrain (splat maps): milestone 5.
- Transparency and alpha testing (alpha is decoded but ignored): alpha-tested foliage in milestone 10,
  transparent effects in milestone 16.
- Normal maps, metallic/roughness and other PBR inputs: not in the roadmap yet; the stylized look may never need
  them. To be raised when a milestone needs them.
- Texture formats other than PNG (JPEG, which glTF also allows, is the cooker's concern in milestone 9).
- Material files on disk unless D3 chooses them; a material editor (milestone 19).
- Golden-image tests (first stable renderer milestones: terrain, shadows).

## Decisions needed before starting

- **D1. Crate for reading images** [open] (PLAN 5, due at milestone 4). Versions checked in the crates.io index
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
- **D2. Where mipmaps are generated** [open].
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
- **D3. How materials are described** [open].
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
- **D4. Where the first textures come from** [open] (CONVENTIONS 8: original content, source and license of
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
- **D5. How the client finds asset files** [open] (three platforms: paths built with `std::path`).
  - **A path fixed at compile time**: `assets/` at the workspace root, found from `CARGO_MANIFEST_DIR`. Works
    with `cargo run` and `cargo test` from any directory, on every platform; a moved binary would not find
    them, which only matters for distribution (milestone 24, the launcher).
  - **Next to the executable or in the current directory**: what a shipped game does; with `cargo run` the
    executable is in `target/`, so development would need copying or a flag.
  - **Embedded in the binary** (`include_bytes!`): nothing to find and no disk reads, but every texture change
    rebuilds the client, the binary grows with the content, and the loading path a real game needs (and its
    errors, scope item 8) is never exercised.
  - **Recommendation: the compile-time path** for now, revisited at milestone 24.
- **D6. Anisotropic filtering** [open]. Mipmaps alone blur surfaces seen at a grazing angle (the far ground)
  more than needed, because a pixel there covers a long, thin area of the texture; anisotropic filtering takes
  several samples along that area. In wgpu 31 it is `SamplerDescriptor::anisotropy_clamp` (1 to 16; anything
  above 1 requires linear filters everywhere). wgpu enables it on Metal and DX12, and on Vulkan when the device
  reports `samplerAnisotropy` (desktop GPUs do); where it is missing, wgpu silently uses 1, so no feature check
  is needed. The cost is a little more texture bandwidth.
  - Options: off (1), 4, 8 or 16.
  - **Recommendation: 16**, the usual choice on desktop GPUs; the mipmap toggle still shows mipmaps' effect
    (its sampler turns anisotropy off, scope item 5), and a later graphics-quality setting (PLAN 4, "research
    and polish") can lower it.
- **D7. Reading the texture files before the first frame** [open]. CONVENTIONS 9 says "no disk or network reads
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
- PNG files of every color type decode to the expected RGBA8 pixels; bad data returns a descriptive error.
  `[check: texture decoding tests]`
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

- Decoding: small PNGs built in the test (with the D1 crate's encoder) in RGBA, RGB, gray, gray with alpha,
  palette and 16-bit decode to the expected RGBA8 pixels; empty, truncated or non-PNG bytes and
  non-power-of-two sizes return errors that name the problem.
- Mipmaps: a 256 × 256 texture has 9 levels, the last 1 × 1; a uniform texture keeps its color at every level;
  a black and white sRGB checker gives sRGB 188 (linear 0.5) at the next level, not 128; a linear texture is
  averaged directly.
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
  leaving the object uniform (a mechanical change, same behavior).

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
