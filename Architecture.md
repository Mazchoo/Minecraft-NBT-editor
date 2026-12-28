# Architecture: Minecraft NBT Structure Editor

A desktop editor for Minecraft structure `.nbt` files, written in Rust. The UI shell is
built with `egui` (via `eframe`) and the 3D viewport is rendered with `wgpu`, embedded
into the egui layout through `egui_wgpu` paint callbacks. The editing experience is
modeled after Blender: a central 3D viewport with smooth, inertia-free navigation,
tools on the left, and data browsing/search on the right.

---

## 1. UI Layout

```
+------+--------------------------------------------------+-----------+
|      |                                                  |           |
| Left |                                                  |   Right   |
| Side |                3D Viewport                       |  Sidebar  |
| bar  |            (wgpu render target)                  |           |
|      |                                                  |  - Search |
| Tools|      - Reference grid (first milestone)          |  - Block  |
|      |      - Structure blocks                          |    picker |
|      |      - Selection highlights                      |  - Props  |
|      |                                                  |           |
+------+--------------------------------------------------+-----------+
|                        Bottom Hotbar                                |
+---------------------------------------------------------------------+
```

```mermaid
graph LR
    subgraph shell [egui Shell]
        LeftPanel["Left Sidebar: Tools"]
        Viewport["Central Viewport (wgpu)"]
        RightPanel["Right Sidebar: Search and Blocks"]
        Hotbar["Bottom Hotbar"]
    end

    LeftPanel -->|active tool| Viewport
    RightPanel -->|selected block| Viewport
    Viewport -->|picked block| RightPanel
```

### Left Sidebar: Tools
Vertical strip of tool buttons (single active tool at a time):
select, place, delete, fill/cuboid, line, cylinder, rotate, translate.
The active tool determines how mouse interaction in the viewport is interpreted.

### Right Sidebar: Block Search & Selection
- **Search field** filtering the known block palette by name.
- **Block picker list** showing matching blocks; clicking one makes it the active
  block for placement tools.
- **Properties panel** (later phase) showing blockstate properties and block entity
  NBT for the current selection.
- **Mods view**, switched to by the "Mods" heading at the top of the sidebar. It
  lists the jars the block caches are built from, in load order: the Minecraft jar
  (File > Set Minecraft Jar) pinned first, then each mod (File > Import Mod). An
  asset in a later jar replaces one of the same id in an earlier jar. Importing a
  mod layers its assets onto the caches as they are; dragging a mod to another place
  changes the order, which **Reload** applies by rebuilding the caches from every jar.
  The Minecraft jar and the mod list are kept in `user_settings.json`.

### Central Viewport
An `egui` widget whose pixels are produced by a `wgpu` render pass injected through
`egui_wgpu::Callback`. The first milestone is a Blender-style reference grid:

- Ground grid on the XZ plane (Minecraft's horizontal plane), with major/minor lines.
- Colored world axes: X = red, Y = green, Z = blue.
- Depth buffer enabled so future block meshes compose correctly with the grid.

### Viewport Navigation (Blender-style, smooth)
- **Scroll wheel**: zooms toward the point currently under the cursor. The cursor ray
  is unprojected into the world and the camera moves along it, so the point under the
  mouse stays fixed while zooming.
- **W / A / S / D**: pans the camera focus point in the camera's horizontal plane.
  Movement is applied per-frame scaled by delta-time and camera distance, giving
  smooth, resolution-independent motion.
- **Mouse drag**: turntable orbit around the focus point. Horizontal drag rotates
  the yaw, vertical drag tilts the pitch (clamped short of the poles to avoid
  flipping).
- **Middle double-click**: moves the camera to two blocks out from the face under
  the cursor, looking straight at the centre of that face.
- **Q**: resets the camera to its starting view. Ignored while a text field has keyboard focus.

---

## 2. Folder Structure

```
Cargo.toml
Architecture.md          # this document
project_plan.md          # phased implementation plan and data models
src/
  main.rs                # eframe entry point, wgpu backend selection
  app.rs                 # top-level App: panel layout, shared editor state
  import/
    mod.rs
    nbt.rs               # structure .nbt file -> World
    jar/
      mod.rs             # client and mod jar import in load order, JarError
      textures.rs        # block texture extraction + manifest
      models.rs          # block model / blockstate extraction + manifests
  ui/
    mod.rs
    left_panel.rs        # tool sidebar (tool enum + buttons)
    right_panel.rs       # Blocks/Mods switch, block search field + block picker list
    mods_panel.rs        # jar load order: drag to reorder, Reload
  modals/                # one module per modal; the viewport opens and acts on them
    mod.rs               # Outcome (open, cancelled, confirmed)
    offset_selection.rs  # Offset Selection (Ctrl+T)
    flip_selection.rs    # Flip Selection (Ctrl+F)
    rotate_selection.rs  # Rotate Selection (Ctrl+R)
    adjust_gamma.rs      # Adjust Gamma (View menu)
  viewport/
    mod.rs               # viewport widget: input handling, hands a Scene to rendering
    camera.rs            # camera state, view/projection math, zoom + pan logic
    raycast.rs           # cursor ray to block face picking
  rendering/             # the only module that touches wgpu
    mod.rs               # public surface: init, SceneMesh, paint(Scene)
    scene_mesh.rs        # world changes -> per-chunk meshes, neighbour face culling
    blocks.rs            # block pipeline, texture array, per-chunk GPU buffers
    block_mesh.rs        # per-block face emission (vertices, UVs, shading)
    grid.rs              # grid pipeline
    grid_mesh.rs         # grid and axis line vertices
    highlight.rs         # placement-target face overlay pipeline
    shaders/
      blocks.wgsl        # textured block vertex/fragment shader
      grid.wgsl          # line vertex/fragment shader (per-vertex color)
```

Planned modules for later phases (per [project_plan.md](project_plan.md)):

```
src/
  nbt/                   # fastnbt-based .nbt parsing and export (Phase 1)
  assets/                # blockstate/model JSON resolution, texture atlas (Phase 1)
  world/                 # sparse 3D voxel grid, palette, edit operations (Phase 1)
  tools/                 # tool implementations: raycasting, placement, shapes (Phase 3)
```

---

## 3. Module Responsibilities & Data Flow

```mermaid
graph TD
    Main["main.rs (eframe + wgpu init)"] --> App["app.rs (App state + layout)"]
    App --> Left["ui/left_panel.rs"]
    App --> Right["ui/right_panel.rs"]
    App --> VP["viewport/mod.rs"]
    VP --> Cam["viewport/camera.rs"]
    VP --> Render["rendering/mod.rs"]
    Render --> Grid["rendering/grid.rs"]
    Render --> Blocks["rendering/blocks.rs"]
    Grid --> Shader["shaders/grid.wgsl"]
```

- **`main.rs`** configures `eframe::NativeOptions` to use the `wgpu` renderer and
  starts the app.
- **`app.rs`** owns all editor state (active tool, block search text, current block,
  camera) and lays out the panels each frame. Panels receive `&mut` slices of that
  state; there is no global state.
- **`current_block.rs`** holds the current block: the last block placed, with its
  variant and rotation, which the Place, Square, Oval, Cube and Ellipsoid tools place
  again. It also holds the block picked in the right sidebar with its variants, and
  makes the icon and label the hotbar shows at its left end.
- **`viewport/mod.rs`** allocates the central panel rect, feeds input (scroll,
  cursor position, WASD key state, delta-time) to the camera, then submits an
  `egui_wgpu::Callback` carrying the view-projection matrix.
- **`viewport/camera.rs`** is pure math: focus point + yaw/pitch + distance,
  producing view and projection matrices, plus `zoom_toward(cursor_ray, amount)` and
  `pan(direction, dt)`.
- **`rendering/grid.rs`** holds the wgpu resources (pipeline, vertex buffer, uniform
  buffer) created once via the `egui_wgpu` renderer callback resources map, and
  records the draw call each frame.

### Rendering integration
`egui_wgpu` runs callback `prepare()` (buffer uploads) and `paint()` (draw commands
inside egui's render pass). The grid pipeline therefore renders directly into the
egui pass, clipped to the viewport rect, sharing egui's depth-stencil configuration.
