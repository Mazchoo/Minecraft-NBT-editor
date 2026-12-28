# Implementation Plan: Minecraft Create Mod NBT Editor

A GUI application that reads, renders, edits and exports Minecraft structure NBT files. Rust, with
`egui` for the UI and `wgpu` for the 3D viewport.

---

## 1. System Architecture

```mermaid
graph TD
    NBT[".nbt structure file"] --> World["World (palette + blocks)"]
    Jar["Minecraft client .jar"] --> Tex["Texture cache"]
    Jar --> Mod["Model cache"]
    Jar --> Def["Blockstate cache"]
    Def --> Mesh
    World --> Mesh["Mesh builder + face culling"]
    Mod --> Mesh
    Tex --> Mesh
    Mesh --> Draw["wgpu draw: blocks, grid, highlight"]
    UI["egui: ribbon, tools, block picker, hotbar, viewport"] --> World
    World --> NBT
```

---

## 2. Data Layers

| Layer | Contents |
| --- | --- |
| NBT structure | `size`, `palette` (`Name` + `Properties`), `blocks` (`pos` + `state` palette index + optional block entity `nbt`) |
| Asset blockstates | Blockstate JSONs from the jar: for each block, the models each of its states draws |
| Asset models | Model JSONs from the jar: cuboid elements (0-16 coordinates) and texture slots, with `parent` inheritance |
| Render mesh | Vertex/index buffers and a 2D texture array of pages, each a grid of texture tiles |

A palette entry is looked up by its `Name` (`minecraft:quartz_pillar`) in the blockstate cache,
which names the models its `Properties` select (4.2).

### 2.1. Resource Ids

Every block, model and texture is keyed by its namespaced id, as Minecraft writes it, so that a
mod's resources sit beside vanilla's without replacing them.

| Resource | Id | Cached file |
| --- | --- | --- |
| Block | `minecraft:quartz_pillar` | none: one entry of the blockstate manifest |
| Model | `minecraft:block/quartz_pillar` | `model_cache/minecraft/block/quartz_pillar.json` |
| Texture | `minecraft:block/quartz_pillar_top` | `texture_cache/minecraft/block/quartz_pillar_top.png` |

*   An id written without a namespace is in `minecraft`, whichever namespace the file naming it is
    in.
*   A cached file sits in the folders its id names: `{namespace}/{path}.{extension}`. Folders
    under `block/` are kept (`create:block/palettes/tile`).
*   A jar entry whose namespace or path could name a file outside the cache directory (`..`, an
    empty part, `:` and the other characters Windows forbids) is skipped.
*   Hand-built geometry, tints and the other behaviour of `CustomBlockKey` (5.1) apply to
    `minecraft` blocks only. `create:chest` is an ordinary block.
*   The block picker and the hotbar show a `minecraft` block without its namespace (`oak_log`) and
    any other block by its whole id. The search looks at the name as shown.
*   **Module:** `src/resource_id.rs`.

---

## 3. Texture Storage

Imported once from a client `.jar` (the only supported source) and read back on demand.

*   **Extraction.** Entries matching `assets/{namespace}/textures/block/{path}.{png|bmp|jpg}`, at
    any depth under `block/`, are written to `./texture_cache/{namespace}/block/{path}`.
*   **Entity tiles.** These `assets/minecraft/textures/{path}.png` entries are entity atlases.
    Each is cut into one file per unwrapped box face, the face at the top-left of a 16x16 square,
    one texel per model unit. A file wider than its layout is the layout scaled up, and so are its
    tiles.

    | Path | Layout | Key |
    | --- | --- | --- |
    | `entity/chest/{file}` | 64 | `chest_{file}_{base\|lid\|lock}_{face}` |
    | `entity/bed/{colour}` | 64 | `bed_{colour}_{part}_{face}` |
    | `entity/conduit/base` | 32 | `conduit_base_shell_{face}` |
    | `entity/skeleton/skeleton`, `entity/skeleton/wither_skeleton`, `entity/zombie/zombie`, `entity/creeper/creeper`, `entity/piglin/piglin`, `entity/player/wide/steve` or `entity/steve` | 64 | `head_{file}_{part}_{face}` |
    | `entity/enderdragon/dragon` | 256 | `head_dragon_{part}_{face}` |

    `{face}` is the face as unwrapped in the atlas (`ModelPart` order), not the side it is drawn on.
    The texture id of a tile is `minecraft:entity/{key}`.
*   **End portal surface.** `entity/end_portal` and `environment/end_sky` are baked into one
    16x16 texture, `minecraft:entity/end_portal_surface`: the sky weighted by the first colour of vanilla's end
    portal shader, plus one window of the star texture per further colour, each texel the brightest
    of a 2x2 square.
*   **Key.** The texture id (`minecraft:block/glass`, 2.1). One key, one file.
*   **Record.** `Texture { file_name, format, has_alpha }`. `file_name` is the path inside the
    cache directory (`minecraft/block/glass.png`). `has_alpha` is set at extraction if any
    pixel has alpha below 255; `bmp` and `jpg` are always `false`.
*   **Manifest.** `./_textures.cache.json`, key → record. Loaded at startup; missing or invalid
    means an empty library until a jar is imported.
*   **Query.** `TextureLibrary::get(key)` returns decoded pixels, memoised. An unknown key or
    unreadable file logs a warning and returns `./assets/image-missing.png`.
*   **Modules** (`src/textures/`): `texture.rs` (record, format), `library.rs` (dictionary, manifest,
    queries). Extraction: `src/import/jar/textures.rs`.

`texture_cache/` and the manifest are gitignored.

---

## 4. Model Storage

Imported from the same jar walk as textures.

*   **Extraction.** Entries matching `assets/{namespace}/models/block/{path}.json`, at any depth
    under `block/`, are written to `./model_cache/{namespace}/block/{path}.json`.
*   **Key.** The model id (`minecraft:quartz_pillar`'s model is `minecraft:block/quartz_pillar`,
    2.1). Every id inside a model (parents, textures) has its namespace written out at extraction.
*   **Record.** `BlockModel { file_name, parent, textures, elements_from }`:
    *   `file_name`: the path inside the cache directory.
    *   `parent`: parent model id, `None` for roots.
    *   `textures`: slot → texture id or `#slot` indirection, as declared.
    *   `elements_from`: id of the nearest model in the chain that declares `elements`; `None`
        when the chain has no geometry. Computed in a second pass after the walk.
*   **Manifest.** `./_models.cache.json`, key → record, slot order stable.

```json
{
  "minecraft:block/quartz_pillar": {
    "file_name": "minecraft/block/quartz_pillar.json",
    "parent": "minecraft:block/cube_column",
    "textures": {
      "end": "minecraft:block/quartz_pillar_top",
      "side": "minecraft:block/quartz_pillar"
    },
    "elements_from": "minecraft:block/cube"
  },
  "minecraft:block/chest": {
    "file_name": "minecraft/block/chest.json",
    "parent": null,
    "textures": { "particle": "minecraft:block/oak_planks" },
    "elements_from": null
  }
}
```

*   **Stale files.** After an import, every file in a cache directory that the new manifest does
    not name is removed, at any depth, with the folders that leaves empty.
*   **Reload.** The manifest is reloaded when its modification time changes, except during a jar
    import.
    A watcher thread checks the modification times, so the UI thread never waits on the disk to
    learn that nothing changed.
*   **Bundles.** `./_models.cache.bundle` and `./_textures.cache.bundle` (`src/cache_bundle.rs`)
    each hold the bytes of every file of one cache directory. At startup a worker reads the
    bundle instead of thousands of small files, whose first read can take over a minute on a
    removable drive. A bundle is stamped with its manifest's size and modification time and is
    rebuilt from the files when that differs. Gitignored; deleting one is always safe.
*   **No blocking on the UI thread.** File and confirmation dialogs are shown from a worker
    thread; the menu entries that open one are disabled until it is answered. A frame slower
    than `Config::SLOW_FRAME` is logged with where the time went. With
    `Config::LOG_TO_FILE` on, the log is written to `./editor.log`; with it off a release build
    logs nowhere.
*   **Modules** (`src/block_models/`): `block_model.rs` (record), `model_json.rs` (serde types),
    `library.rs` (dictionary, manifest, resolution). Extraction: `src/import/jar/models.rs`.

`model_cache/` and the manifest are gitignored.

### 4.1. Resolution

`ModelLibrary::resolve(name, properties)` returns a `ResolvedBlock`, memoised per (name, properties):

1. Look up the name in the blockstate cache and select the models for the properties
   (4.2). Each selected model becomes one part, with the blockstate's `x`, `y` and `uvlock`.
2. A block with no definition uses the model of the same name (`{namespace}:block/{name}`).
   Vanilla's wall signs then map to the standing sign's model and its banners to `banner` when
   they have no model of their own.
3. Per part, walk the parent chain (depth cap 32), merging texture dictionaries child-first and
   following `#slot` indirections. An unresolved slot is left empty and draws the missing texture.
4. Read the elements from `elements_from` and bind each face's texture to a `TextureLibrary` key.
   No `elements_from` marks the part as a block entity.
5. An unknown model or a chain over the depth cap logs a warning and makes that part a full cube
   with the missing texture on every face.

### 4.2. Blockstates

*   **Extraction.** Entries matching `assets/{namespace}/blockstates/{path}.json`.
*   **Key.** The block id (`minecraft:redstone_wire`, 2.1).
*   **Record.** `BlockDefinition`, with the namespace of each model id written out and weighted
    model lists reduced to their first entry:
    *   `Variants`: a list of `{ properties, apply }`. One model per state.
    *   `Multipart`: a list of `{ when, apply }`. `when` is a property test (each property against
        a list of allowed values), `Or`, `And`, or absent.
    *   `apply`: `{ model, x, y, uvlock }`.
*   **Manifest.** `./_blockstates.cache.json`, key → record. Gitignored. Reloaded when its
    modification time changes.
*   **Selection.**
    *   `Variants`: the first variant whose properties all match. A state that matches none takes
        the first variant it does not contradict, an unrotated one if there is one.
    *   `Multipart`: every case whose `when` holds or is absent. No case means nothing is drawn.
*   **States of a block.** `Variants`: one per variant. `Multipart`: every combination of the
    values its conditions test. Booleans, wall heights (`none`/`low`/`tall`), wire sides
    (`none`/`side`/`up`) and bamboo leaves (`none`/`small`/`large`) are completed to their full
    set. At most `Config::MAX_BLOCK_VARIANTS` (1024).
*   **Module:** `src/block_models/block_definition.rs`.

Caches imported before blockstates were kept have no definitions: every block then uses the model
of the same name, and the picker lists the blocks the models are named after. The ribbon then shows
a notice to set the jar again.

---

## 5. Drawing Blocks

### 5.1. Types

| File | Contents |
| --- | --- |
| `models/block.rs` | `Face`, `Block`, `BlockPart`, `BasicBlock`, `FACE_CORNERS` |
| `models/block_type.rs` | `BlockType` |
| `models/element.rs` | `Element`, `ElementFace`, `ElementRotation`, `StateRotation`, tint table |
| `models/sign.rs`, `models/banner.rs`, `models/chest.rs`, `models/bell.rs`, `models/head.rs`, `models/bed.rs`, `models/conduit.rs`, `models/end_portal.rs`, `models/liquid.rs` | Hand-built geometry for signs, banners, chests, bells, mob heads, beds, the conduit, the end portal, the end gateway and liquids |
| `models/entity_model.rs` | `ModelBox`, `Placement`: vanilla entity-model boxes placed in block space; entity atlas tiles |
| `custom_block_keys.rs` | `CustomBlockKey`: every block key with behaviour its model does not describe |
| `rendering/block_mesh.rs` | `BlockVertex`, face emission |
| `rendering/scene_mesh.rs` | Per-chunk meshes kept in step with the world, neighbour culling |
| `rendering/blocks.rs` | Texture array, per-chunk GPU buffers, block pipeline |
| `rendering/grid.rs`, `grid_mesh.rs` | Reference grid and world axes |
| `rendering/highlight.rs` | Placement-target face overlay |

A `Block` is one palette entry: `name`, `properties`, `block_type`, `parts` and the chain's
`particle_texture`. A `BlockPart` is one model's `elements` plus a `StateRotation` and `uvlock`.

`BlockType::classify` decides in this order:

| Type | Condition | Drawn as |
| --- | --- | --- |
| `Invisible` | air, cave_air, void_air, barrier, structure_void, light | nothing |
| `Sign(SignKind)` | no geometry, `*_sign` / `*_wall_sign` / `*_hanging_sign` / `*_wall_hanging_sign` | hand-built boxes |
| `Banner(BannerKind)` | no geometry, `*_banner` / `*_wall_banner` | hand-built boxes |
| `Chest(ChestKind)` | no geometry, `chest` / `trapped_chest` / `ender_chest` | hand-built boxes |
| `Head(HeadKind)` | no geometry, a mob head or skull, floor or wall | hand-built boxes |
| `Bed` | no geometry, `*_bed` | hand-built boxes |
| `Conduit` | no geometry, `conduit` | hand-built box |
| `EndPortal(EndPortalKind)` | no geometry, `end_portal` / `end_gateway` | hand-built box |
| `Liquid` | no geometry, `water` / `lava` / `bubble_column` | full cube |
| `BlockEntity` | any other block with no geometry | inset placeholder cube |
| `Basic(BasicBlock)` | parent `minecraft:block/cube_all` or `minecraft:block/cube_column`, no property rotation | full-cube fast path |
| `Elements` | everything else | element list |

The block names in these conditions are those of `minecraft` blocks (2.1).

### 5.2. Coordinates

| Face | Axis | Plane |
| --- | --- | --- |
| `Down` | -Y | `y = 0` |
| `Up` | +Y | `y = 1` |
| `North` | -Z | `z = 0` |
| `South` | +Z | `z = 1` |
| `West` | -X | `x = 0` |
| `East` | +X | `x = 1` |

*   One block is one world unit. NBT position `[x, y, z]` occupies `[x, x+1] × [y, y+1] × [z, z+1]`.
*   Model coordinates are 0-16 (allowed -16 to 32) and are divided by 16.
*   Corners wind counter-clockwise from outside; back faces are culled on the GPU.
*   UV `v = 0` is the top of the texture.

### 5.3. Basic Blocks

One full-cube element, six faces, full-texture UVs.

| `BasicBlock` | Parent | `down` / `up` slot | side slot |
| --- | --- | --- | --- |
| `All` | `cube_all` | `all` | `all` |
| `Column` | `cube_column` | `end` | `side` |

Each face emits the four `FACE_CORNERS` corners and two triangles: 24 vertices, 36 indices per cube.

### 5.4. Elements

An element is a box `from`–`to` with an optional rotation, up to six faces, and a `shade` flag.

*   **Rotation.** One axis, angle in {-45, -22.5, 0, 22.5, 45}, about `origin`. `rescale` scales the
    two perpendicular axes by `1 / cos(angle)`.
*   **Planes.** An axis where `from == to` emits only the two faces in that plane.
*   **Faces.** An absent face is not drawn.

### 5.5. Faces

`ElementFace { texture, uv, uv_rotation, cullface, tint_index }`.

*   `uv` defaults to the element bounds projected onto the face. Reversed rectangles mirror the
    texture.
*   `uv_rotation` is 0, 90, 180 or 270.
*   Tint comes from a fixed table by `CustomBlockKey`: grass green, foliage green, lily pad green, water blue,
    redstone by `power`, melon and pumpkin stems by `age`, otherwise white.
*   Shading is multiplied into the vertex colour: `Down` 0.5, `Up` 1.0, `North`/`South` 0.8,
    `West`/`East` 0.6, or 1.0 with `shade: false`.

`BlockVertex { position, uv, tile, color }`.

### 5.6. Palette Property Transforms

A part's `StateRotation` (one of the 24 quarter-turn orientations) and `uvlock` come from its
blockstate's `x` and `y` (4.2), followed by the block's free turn, if it has one (6.6).

When the block's definition reads neither `axis` nor `facing`, or the block has no definition,
those properties turn every part instead:

| Property | Rotation |
| --- | --- |
| `axis=x` | x 90, y 90 |
| `axis=z` | x 90 |
| `facing=up` | none |
| `facing=down` | x 180 |
| `facing=north` / `east` / `south` / `west` | x 90, then y 0 / 90 / 180 / 270 |

`facing` turns the block so its top points that way and its bottom rests on the opposite side.

It is applied about the block centre `(8, 8, 8)`, X then Y, after element rotation. X 90 turns
north to down and up to north; Y 90 turns north to east. A rotated part
culls against the rotated `cullface` direction. `uvlock` counter-rotates `Up`/`Down` UVs by the Y
rotation. A `Basic` block with a non-identity rotation is drawn as `Elements`, as is a block of
more than one part.

### 5.7. Blocks Without Geometry

*   `BlockEntity`: a cube inset by 1/16 on every side, textured with the `particle` texture.
*   `Sign`: board and post, wall board, or hanging board on chains, from the `particle` texture,
    turned by `rotation` (22.5° steps) or `facing`. Text is not drawn.
*   `Banner`: pole, crossbar and flag. Wood uses `particle`; the flag uses `<colour>_wool`. Patterns
    are not drawn.
*   `Chest`: base, lid and lock, closed, turned by `facing`. Faces use the chest tiles (3) of the
    `normal`, `trapped` or `ender` atlas. `type=left` / `right` use the `_left` / `_right` atlas
    and reach the shared side of the cell; `ender_chest` is always single.

*   `Head`: the mob's vanilla head model from its entity texture (3): an 8x8x8 head; zombie and
    player add a hat layer 0.25 larger; piglin is a 10x8x8 head with snout and tusks, without
    ears; the dragon is upper head, upper lip, closed jaw, scales and nostrils at 3/4 scale, with
    the snout reaching outside the cell. A floor head stands on the floor, its face north at
    `rotation=0`, turned clockwise from above in 22.5° steps. A wall head is a quarter block up,
    against the wall opposite `facing`, its face towards `facing`. Player heads show the default
    skin.
*   `Bed`: the half named by `part`, a 16x16x6 mattress 3 to 9 units up with two 3x3x3 legs at its
    far end, from the colour's bed atlas. The head half's pillow points `facing`. The mattress
    end each half shares with the other is not drawn.
*   `Conduit`: an inactive conduit's 6x6x6 shell at the centre of the cell, from the `base` atlas.
*   `EndPortal`: unshaded, `end_portal_surface` on every face drawn. The end portal is 6 to 12 units
    up, top and bottom only. The end gateway is a full cube, each face culled by its neighbour.
*   `Liquid`: a full cube from the `particle` texture, each face culled by its neighbour. Water and
    bubble columns are tinted water blue.

Entity-model boxes are placed as vanilla's renderer places them, Y down in the model, and each
face draws the tile of the unwrapped face that lands there, with the UV orientation and rotation
vanilla's `ModelPart` gives it.

`bell` has geometry for its frame only. Its body (6x7x6) and lip (8x2x8) are added as a further
part, unrotated, from the `bell_top`, `bell_side` and `bell_bottom` textures.

### 5.8. Textures on the GPU

*   Each distinct texture key gets a tile, `Config::TEXTURE_SIZE` (16) square. Tile 0 is the
    missing texture.
*   Tiles are packed in order into pages, `Config::TEXTURE_PAGE_TILES` (16) tiles per side
    (256x256 pixels, 256 tiles). Each page is one layer of a 2D texture array, so 256 layers
    hold 65,536 tiles.
*   The fragment shader finds a tile's page and grid cell from its index and reads the nearest
    texel, clamped to the tile's edge.
*   Animation strips (taller than wide) use the first frame. Larger images are resampled.
*   One draw pass; fragments with alpha below 0.1 are discarded.

### 5.9. Mesh Assembly

Each palette entry in use is resolved once into a `Block` and its texture keys are assigned tiles.
Cells are grouped into chunks of `Config::MESH_CHUNK_SIZE` blocks a side, each with a mesh and GPU
buffers of its own; every cell emits the faces its six neighbours leave uncovered.

*   Placing or removing a block rebuilds its chunk, and the chunk of each of its six neighbours.
    Other chunks are left as they are.
*   The texture pages are uploaded again only when a texture is used for the first time.
*   Importing a structure or reloading the model cache rebuilds every chunk.

### 5.10. Face Culling

*   A face with a `cullface`, or one spanning a whole side of its cell, is skipped when the
    neighbour on that side fully covers the shared face with an opaque texture, or is the same
    block and fully covers it with any texture (glass against glass, water against water). Nothing
    else is culled.
*   A texture key outside the library is as opaque as the missing texture image.
*   `Block::occlusion_mask` gives the sides a block fully hides. `Invisible`, `BlockEntity`, `Sign`,
    `Banner`, `Chest`, `Head`, `Bed`, `Conduit` and `EndPortal` hide nothing. `Liquid` hides the
    sides whose texture is opaque.

---

## 6. Editing

### 6.1. Placement

The cursor ray hits the nearest block face, or the ground plane (`y = 0`), treated as a face of the
cell on its far side: the `Up` face of the cell below when seen from above, the `Down` face of the
cell above when seen from below. So everything placed on the ground goes in the cells against it on
the viewer's side: `y` 0 to 1 on top of the grid, -1 to 0 underneath. Blocks take priority from
either side of the ground: the ground is hit only when the ray reaches no block. The hit face is highlighted: `Config::HIGHLIGHT_COLOR` with the Place
tool, `Config::HIGHLIGHT_FACING_COLOR` with the Extend tool, `Config::HIGHLIGHT_ROTATE_COLOR` with
the Rotate tool, `Config::HIGHLIGHT_VARIANT_COLOR` with the Variant tool,
`Config::HIGHLIGHT_PUSH_COLOR` with the Push tool, `Config::HIGHLIGHT_FLIP_COLOR` with the Flip
tool, `Config::HIGHLIGHT_DUPLICATE_COLOR` with the Duplicate tool, `Config::HIGHLIGHT_SQUARE_COLOR`
with the Square tool, `Config::HIGHLIGHT_OVAL_COLOR` with the Oval tool, `Config::HIGHLIGHT_CUBE_COLOR` with the Cube tool, `Config::HIGHLIGHT_ELLIPSOID_COLOR` with the Ellipsoid tool. The Rotate, Variant, Push, Flip and Duplicate tools ignore the ground.

*   **P** switches to the Place tool, **E** to the Extend tool, **R** to the Rotate tool, **V**
    to the Variant tool, **T** to the Push tool, **F** to the Flip tool, **G** to the Duplicate
    tool, **H** to the Square tool, **J** to the Oval tool, **K** to the Cube tool and **L** to the Ellipsoid tool. The hotbar shows the active tool after the current block (6.5). The keys are ignored while a text field
    has keyboard focus.
*   **Click** with Place or Extend places a block in the empty cell outside the highlighted
    face. Place places the current block (6.5) exactly as it is, variant and rotation included.
    Extend starts from the picked block in the variant chosen with Tab. The Extend tool always rests the bottom of
    the block on the hit face. The block is stood upright when it has a state for that (`axis=y`,
    or else `facing=up`), then turned as the Rotate tool turns it (6.6): not at all on top of a
    block, a quarter turn against a side, a half turn under one. A state that draws the turned
    block is used when there is one (`facing`, `axis`, a stair's `half=top`); otherwise the block
    keeps its state and takes a free turn.
*   **Click** with Extend and a stair selected (a state with `facing`, `half` and a stair `shape`)
    shapes the stair by where on the face the click lands, before it is turned. The new cell is
    cut into 3 × 3 × 3 parts; the click picks one of the 9 against the hit face. The table reads
    with the hit face as the floor, so "horizontal" is along the face and the stair's `half` is
    always the one against it:

    | Part | Stair placed |
    | --- | --- |
    | Corner (8) | Outer corner with its raised quarter in that corner; `half` from the corner's height |
    | Middle of a horizontal edge (8) | Straight, `facing` that edge; `half` from the edge's height |
    | Middle of a vertical edge (4) | Inner corner around that edge; `half` unchanged |
    | Middle of the face | The selected variant, unchanged |
*   **Click** with Extend and a fence or wall selected (6.5) joins it by the same parts, again
    with the hit face as the floor: the post stands out from the face. A wall's
    arms are `tall` and its post is always raised:

    | Part | Fence or wall placed |
    | --- | --- |
    | Corner (8) | Post with the two arms that go around that corner |
    | Middle of a horizontal edge (8) | Post with one arm towards that edge |
    | Middle of a vertical edge (4) | Post with the two arms that go around that edge |
    | Middle of the face | Lone post |
*   **Click** with Extend and a rail selected (a `shape` that is one of the rail shapes) shapes
    the rail by the hit face and the clicked part. The rail is never turned; other properties
    (`powered`) are kept. A shape the block has no variant for (powered, detector and activator
    rails have no curves) gives `north_south`:

    | Hit face | Part | Rail placed |
    | --- | --- | --- |
    | Top of a block | Corner (4) | The curve with that corner as its inner corner (`north_east`, ...) |
    | Top of a block | Middle of an edge (4) | Flat, running towards that edge: `north_south` or `east_west` |
    | Top of a block | Middle | `north_south` |
    | Side of a block | Any | Climbing that side: `ascending_west` against a block's east face |
    | Underside of a block | Any | `north_south` |
*   **Click** with Rotate turns the highlighted block about the axis through the hit face (6.6).
*   **Click** with Variant changes the highlighted block to its next variant (6.8). **Right
    click** changes it to its previous variant instead of deleting it.
*   **Click** with Push moves the highlighted block one cell away from the hit face, together
    with the unbroken row of blocks behind it in that direction. Block states are unchanged.
*   **Click** with Flip places a mirror image of the highlighted block, across the hit face, in the
    empty cell outside it (6.7). The original is unchanged. It is a `PlaceBlock`.
*   **Click** with Duplicate places a copy of the highlighted block, in the same state, in the
    empty cell outside the highlighted face. It is a `PlaceBlock`.
*   **Click** with Square sets the first corner of a rectangle on the highlighted face. The
    rectangle lies in that face's plane; its opposite corner follows the cursor across the plane,
    over blocks and empty space alike, and the highlight covers the whole rectangle, at most
    `Config::MAX_SQUARE_SIDE` blocks a side. A second click fills it with the current block as
    one `PlaceSquare`, in the cells outside the face, as with Place. Occupied cells are kept.
    Escape, a right click or changing tool drops the rectangle instead.
*   **Click** with Oval works as with Square, but the second click fills the oval inscribed in
    the rectangle, as one `PlaceOval`, and the highlight covers that oval. A cell is in the oval
    when its centre is inside it or on its edge, so a square rectangle gives a circle and one
    under 3 blocks wide is filled whole.
*   **Click** with Cube sets out a rectangle with two clicks as with Square, which becomes the
    base of a cuboid instead of being filled. The cuboid's height then follows the cursor along
    the line square to the base through its second corner, to either side of the base, at most
    `Config::MAX_SQUARE_SIDE` blocks, and the highlight covers every face of the cuboid. A third
    click fills it with the current block as one `PlaceCuboid`. Escape, a right click or
    changing tool drops the cuboid at either stage.
*   **Click** with Ellipsoid works as with Cube, but the third click fills the ellipsoid inscribed
    in the cuboid, as one `PlaceEllipsoid`. The highlight covers the oval inscribed in the base
    while it is set out, then the outside of the ellipsoid. A cell is in the ellipsoid when its
    centre is inside it or on its surface, so a cubic cuboid gives a ball.
*   **Right click** removes the highlighted block, except with the Variant and Select tools.
*   **Right click** with Square, while no rectangle is being set out, sets the first corner of a
    rectangle of blocks to remove instead. The rectangle lies in the layer of the clicked block
    (on the ground, the cells against it on the viewer's side); its opposite corner follows the cursor as when placing,
    and the highlight covers it in `Config::HIGHLIGHT_DELETE_COLOR`. A second right click removes
    every block in it as one `RemoveSquare`. Escape, a left click or changing tool drops the
    rectangle instead.
*   **Right click** with Oval works as with Square, but the second right click removes every
    block in the oval inscribed in the rectangle, as one `RemoveOval`, and the highlight covers
    that oval.
*   **Right click** with Cube sets out a rectangle with two right clicks as with Square, which
    becomes the base of a cuboid of blocks to remove, in the layer of the clicked block. The
    cuboid's height then follows the cursor as when placing, to either side of the base, and the
    highlight covers every face of it in `Config::HIGHLIGHT_DELETE_COLOR`. A third right click
    removes every block in it as one `RemoveCuboid`. Escape, a left click or changing tool drops
    the cuboid at either stage.
*   **Right click** with Ellipsoid works as with Cube, but the third right click removes every
    block in the ellipsoid inscribed in the cuboid, as one `RemoveEllipsoid`, and the highlight
    covers the oval inscribed in the base, then the outside of the ellipsoid.

### 6.2. Undo

Each edit is a `Transaction`. `History` applies it, keeps the last `Config::undo_history_limit()`
(default 100), and Ctrl+Z undoes the newest.

| Transaction | Apply | Undo |
| --- | --- | --- |
| `PlaceBlock` | Place a block state in an empty cell | Remove it, if the cell still holds that state |
| `PlaceBlockFacing` | `PlaceBlock` with `facing` set to the hit face, or a stair, fence or wall shaped by the clicked part (6.1) | Same as `PlaceBlock` |
| `PlaceCuboid` | Place one block state in every empty cell of a cuboid of cells | Remove each placed block whose cell still holds that state |
| `PlaceEllipsoid` | Place one block state in every empty cell of the ellipsoid inscribed in a box of cells | Remove each placed block whose cell still holds that state |
| `PlaceSquare` | Place one block state in every empty cell of a box of cells | Remove each placed block whose cell still holds that state |
| `PlaceOval` | Place one block state in every empty cell of the oval inscribed in a box of cells | Remove each placed block whose cell still holds that state |
| `RemoveSquare` | Remove the block in every occupied cell of a box of cells | Put each back, if its cell is still empty |
| `RemoveOval` | Remove the block in every occupied cell of the oval inscribed in a box of cells | Put each back, if its cell is still empty |
| `RemoveCuboid` | Remove the block in every occupied cell of a cuboid of cells | Put each back, if its cell is still empty |
| `RemoveEllipsoid` | Remove the block in every occupied cell of the ellipsoid inscribed in a box of cells | Put each back, if its cell is still empty |
| `RemoveBlock` | Remove the block in a cell | Put it back, if the cell is still empty |
| `ChangeVariant` | Replace a block's properties with those of another variant (6.8) or of the turned state (6.6) | Restore the state, if the cell still holds the changed one |
| `PushBlocks` | Move a block and the row behind it one cell away from the hit face | Move them back, if each still holds its pushed block and the emptied cell is still empty |

### 6.3. World Storage

The world mirrors the structure file:

*   **Palette.** `Vec<BlockState { name, properties }>`, matching NBT `Name` and `Properties`.
    Names are namespaced; a name written without one gets `minecraft:`. The default state has no
    properties. Entries are only appended, so indices are stable.
*   **Blocks.** Cell → palette index (`state`).

### 6.4. Import

**File → Import NBT** reads a structure `.nbt` file (gzipped or raw) and replaces the world with
it.

*   `palette` is taken as written, so `state` indices match the file. A file with `palettes`
    instead uses its first variant.
*   Each `blocks` entry sets its `pos` cell to its `state`. Cells of `minecraft:air`, `cave_air`
    and `void_air` are left empty.
*   The whole file is kept as an NBT tree (`src/nbt.rs`) for export (6.9): tags in file order,
    list element types, strings as raw bytes. Writing the tree gives the bytes it was read from.
*   The undo history is cleared and the camera frames the imported blocks.
*   A file that fails to parse, a `pos` without three values, or a `state` outside the palette
    logs an error and leaves the world unchanged.
*   **Module:** `src/import/nbt.rs`.

**File → Clear Design** empties the world, asking for confirmation first
unless it has no blocks. The imported file and
the undo history are dropped, so the next export starts from an empty structure. The camera is
not moved.

### 6.5. Block Picker and Variants

*   The right panel lists each block once, by block id, whatever its variants. A `minecraft`
    block is listed and searched for without its namespace, any other by its whole id (2.1).
*   Selecting a block lists its states (4.2) and starts on an unrotated variant, or for a
    multipart block the first combination that draws a model. A multipart block's `down`
    property varies slowest with `true` first, so it starts attached to the block below: a chorus
    plant starts as its core with an arm to the ground.
*   Every variant of every block can be reached with the Variant tool. For convenience, a block
    whose properties fit a known pattern (a stair, a fence, a wall, a rail) is also shaped by the part of
    the cell that was clicked when it is placed (6.1), and lists its variants in an order that
    makes them easier to find. A pattern is recognised by the block's properties, not its name.
*   A stair lists the shapes of each `facing` and `half` as `straight`, `outer_left`,
    `outer_right`, `inner_left`, `inner_right`, and starts on `straight`.
*   A fence (a boolean for each of the four sides, no `up` or `down`; glass panes and iron bars
    too) lists its lone post first, then the east-west run, then the north-south run, then every
    other combination.
*   A wall (a height of `none`, `low` or `tall` for each side, and a boolean `up` for its post)
    lists the same three first, with `tall` arms and its post raised.
*   Properties hand-built geometry reads but the blockstate file does not list multiply the
    states, default value first: beds list `part=foot` and `part=head`.
*   **Tab** moves to the next variant and **Shift+Tab** to the previous, wrapping. Both are
    ignored while a text field has keyboard focus.
*   The **current block** (`current_block.rs`) is the last block placed, with its variant and
    its rotation. The Place, Square, Oval, Cube and Ellipsoid tools always place it exactly as
    it is. Picking a block in the block picker, or changing its variant with Tab, makes that
    block the current one, without a rotation. A block placed by Extend, Flip or Duplicate,
    or changed by Rotate or Variant, becomes the current one as it then is; one of another block also picks that block in the
    block picker, when the picker lists it. A block selected by a single click with the Select
    tool, without Ctrl, becomes the current one in the same way. Push and undo leave it alone.
*   Extend does not start from the current block but from the picked block in the variant
    chosen with Tab, so that the bottom of the block always goes to the hit face.
*   The hotbar shows the current block at its left end: an icon,
    `HOTBAR_ICON_SIZE` points a side, with the texture of one of the block's sides (north
    first, the top last, in the block's tint, the first frame of an animated texture), then its
    name, its variant and its rotation: `oak_stairs (3/40) [facing=east, half=bottom, ...],
    rotation: none`. The position (`3/40`) is shown while the variant is the one chosen with
    Tab. A rotation is stated as where the block's top and north side point: `top to east,
    north to down`. The previous and next variants are on the right.

### 6.6. Rotation

A click with the Rotate tool turns the block a quarter turn about the axis through the hit face,
clockwise as seen looking at that face. The block is turned as it is drawn, so every block turns
about every face. The result is the first of these that applies (`viewport::rotated`):

1.  **A state that draws the turned block exactly** (`rendering::drawn_faces`: the same textures
    in the same places, the same way up). The states tried are:
    *   every variant of the block (6.5), over the block's other properties;
    *   the state without each of `facing`, `axis` and `rotation`;
    *   for a block built by hand (5.7) or one without a blockstate file, the state with its
        properties turned (`BlockState::rotated`, below), from the orientation it is drawn in.

    Of those that match, the one that changes the fewest properties is taken.
2.  **A state that draws the same textures in the same places**, only their direction
    differing, when every such state is drawn the same and the turn moves a texture at all. A log
    tipped on its side becomes `axis=x`; stairs turned about the vertical take the next `facing`
    although their variants keep the planks running one way.
3.  **A free turn.** The state keeps its properties and gains `editor_turn`
    (`variants_constants::TURN_PROPERTY`), the faces its top and north side now point to, as
    `{top}_{north}`: a door laid flat, a barrel spun on its end, a chest on its side.

*   A free turn is applied to every part after the part's own rotation (5.6). Free turns add up,
    and a turn that brings the block back to how a state draws it removes the property.
*   `editor_turn` is not a blockstate property and is not written to NBT. A state with a free
    turn, or with a `facing` the block has no variant for, is exported as the state of the block
    that is drawn the same (`export::nbt::written_state`): with the same textures if there is
    one, or else the same shape, and of several the one that changes the fewest properties. A
    trapdoor turned to stand against a wall is written `open=true`; a turned stone block is
    written as plain stone. Only when no state of the block is drawn like it does exported NBT
    store the orientation the free turn gives instead (`BlockState::exported`), for mods that
    turn blocks vanilla cannot:
    *   `facing` takes the direction the turn moves it to, whether or not the block has a variant
        for it: a door laid flat is `facing=up`.
    *   A state without `facing` has its `axis` turned.
    *   A state with neither gains `facing`, naming where its top points, when that is not up.
    *   A turn about the direction the block faces has no property and is not stored.
*   A state whose `facing` the block has no variant for is drawn from the first `facing`, in the
    order of the variants, that it has one for with the state's other properties
    (`BlockDefinition::stand_in_facing`), turned the shortest way to face as the state says. An
    exported door with `facing=up` opens lying flat.
*   OBJ and GLB exports draw the block turned.
*   The change is a `ChangeVariant` transaction.

`BlockState::rotated(face)` turns a state's properties a quarter turn about the axis through
`face`:

| Property | Turned value |
| --- | --- |
| `facing` | the direction it turns to |
| `axis` | the axis it turns to |
| `rotation` | +4 about `Up`, -4 about `Down`, unchanged about a side |
| `north`, `east`, `south`, `west`, `up`, `down` | each value moves to the side it turns to |

*   A turn that would move a side value to a side the state has no property for is not possible.
*   When the quarter turn is not possible or changes nothing, the half turn is taken, then the
    three-quarter turn. The Rotate tool takes the result only when it draws the turned block.
*   A state may leave out `rotation` or `facing` although the block is drawn by them. Each missing
    one is written out first when some value of it changes how the block is drawn
    (`Block::draws_like`), as the value that draws it the same
    (`BlockState::with_implicit_orientation`). `rotation` tries 0, 4, 8, 12; `facing` tries
    `variants_constants::IMPLICIT_FACINGS` in order.

### 6.7. Flipping

`BlockState::flipped(face)` mirrors a state across the plane through the block's centre parallel
to `face`, so `face` and its opposite swap. Only the block's properties change:

| Property | Flipped value |
| --- | --- |
| `facing` | reversed when on the flip axis |
| `editor_turn` | the free turn (6.6) mirrored across the flip plane |
| `axis` | unchanged |
| `rotation` | `16 - r` across `East`/`West`, `8 - r` (mod 16) across `North`/`South`, unchanged across `Up`/`Down` |
| `north`, `east`, `south`, `west`, `up`, `down` | the two values on the flip axis swap |
| `half`, slab `type` | `top` ↔ `bottom` across `Up`/`Down` |
| `face`, `attachment` | `floor` ↔ `ceiling` across `Up`/`Down` |
| `vertical_direction` | `up` ↔ `down` across `Up`/`Down` |
| chest `type`, `hinge` | `left` ↔ `right` across a side |
| stairs `shape` | `inner_left` ↔ `inner_right`, `outer_left` ↔ `outer_right` across a side |
| rail `shape` | the direction on the flip axis reverses (`north_east` ↔ `north_west` across `East`) |

*   The swapped values are `FLIPPED_VALUES` in `src/constants.rs`.
*   A flip that would move a side value to a side the state has no property for is not possible.
*   When the flip is not possible or changes nothing, the Flip tool places an unchanged copy.
*   The flipped value is not checked against the block's blockstate file.

### 6.8. Variant Cycling

`ModelLibrary::next_variant(name, properties)` gives the state after a placed block's in the
block's list of states (6.5), wrapping from the last to the first.
`ModelLibrary::previous_variant` gives the state before it, wrapping from the first to the last;
a right click with the Variant tool uses it.

*   The block's current state is the first listed state whose properties it all has.
*   A block that matches no listed state goes to the first, or backwards to the last.
*   Properties the listed states do not name are kept.
*   A block with one state does not change.

### 6.9. Export

**File → Export NBT** writes the world to a gzipped structure `.nbt` file. Importing a file and
exporting it without edits gives a byte-identical file.

*   The export starts from the imported file and replaces `size`, the palette and `blocks`. Every
    other tag (`entities`, `DataVersion`, mod tags) and the order of the tags are the file's. A
    world that was not imported starts from an empty structure with `DataVersion`
    `EXPORT_DATA_VERSION` (3465, Minecraft 1.20.1).
*   **Blocks.** The file's entries, in file order, for cells that still hold a block, each with
    its current `state`; then the cells the file did not have, ordered by y, x, z. An entry of a
    removed block is dropped. An air entry is kept until a block is placed in its cell.
*   **Block entities.** An entry keeps its `nbt` while its cell holds a block of the same name. The
    data belongs to the cell: a block moved to another cell is written without it.
*   **Palette.** The file's entries, unchanged, then the states the editor added that a block
    uses. A file with `palettes` gets the added states in each of them.
*   **Size.** The file's `size`, enlarged to cover every block.
*   **Positions.** Start at zero. Blocks below zero on an axis move the whole structure, entities
    included, up that axis. How far is written in the `nbt_editor_offset` tag (three integers),
    which Minecraft ignores. An import moves the blocks back by it, so cells below zero stay
    where they were. A structure is never moved by less than its file was.
*   **Compression.** gzip as Minecraft writes it: zlib level 6, no time or file name in the
    header. `flate2` uses the C zlib backend for this.
*   **Module:** `src/export/nbt.rs`. The keys of the tags the editor adds to the file are in
    `src/custom_export_keys.rs`.

### 6.10. OBJ Export

**File → Export OBJ** writes the surface of the world that can be seen from outside it to a
Wavefront `.obj` file. Cavities are left out.

*   **Outside.** The cells a path from beyond the structure leads into. A path steps between
    cells sharing a side unless the block in either cell closes that side with a full opaque
    face. A space behind transparent blocks is outside; a sealed room is a cavity.
*   **Faces.** A face is written when the renderer would draw it (5.x culling) and it does not
    face a cavity. A block inside a cavity is not written. A block closing a cavity off is
    written as the faces lying on its sides that face outside.
*   **Geometry.** Quads wound counter-clockwise from outside, in world coordinates, one block per
    unit. Positions and texture coordinates are rounded to `1 / OBJ_UNITS_PER_BLOCK` and each
    distinct one is written once.
*   **Materials.** `<name>.mtl` beside the file, one material per texture and tint, named after
    the texture's file stem, with its namespace in front when that is not `minecraft`. Each has a
    PNG in `<name>_textures/`, with the tint multiplied in; an animated texture gives its first
    frame. Directional shading is not written.
*   **Module:** `src/export/obj.rs`.

---

## 7. Implementation Phases

### Phase 1: Core Data

NBT parsing, texture and model caches, model resolution, world storage.

### Phase 2: Rendering

wgpu pipelines, mesh builder with culling, raycast face highlight.

- Blocks are uploaded in chunks in terms of vertex data
- When a block is placed culling is checked on all its faces, when a full block faces a full block then the faces cancel each other out and the mesh is altered so that those two faces are not rendered.

### Phase 3: Editor

egui panels (tools, block picker, properties, hotbar) and commands: placement, deletion, selection,
translation, rotation, and line, cuboid and cylinder placement.

- A symbol indicates the type of placement tool
- All updates are done by transactions and they can be reveresed
- There is a queue kept of all previous updates and can be undone with Ctrl+Z

### Phase 4: Import and Export

Importing comes from an NBT file

Export can export to the same NBT file

Requirements
- Importing and then exporting the same file should give an identical result
- Exporting to Minecraft exports block with state and orientation
- Exporting to obj with cavities removed is supported
- Exporting to glb with cavities removed is supported

### Phase 5: Re-usable components

In CAD file they are called blocks or re-usable components in a design.
There are also layers to classify blocks and entities and determine individual behavior.

### Phase 6: Layers

## Open Issues

- (WIP) Support mods block import
- Right click with rotation tool rotates the other way
- Support rotating the highlighted selection
- Searching for a block and then pressing space after the search is complete
- Suface painting
- Filling by volume
- Column tool
- 3D parabola tool
- Extending with Ctrl extends entire face
- Bug: selection after undo does not go back to where it was
- Unselect all button
- Making a color pallette of n colors from selected blocks
- Hot bar blocks based on most common selection
- Save and edit hot bar
