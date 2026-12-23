# Requirements: Asciicker Rust Port

**Defined:** 2026-02-20
**Core Value:** The CPU rasterizer must produce visually identical output to the C++ engine — same glyphs, same colors, same depth ordering — so that existing Asciicker worlds render correctly in the Rust port.

## v1 Requirements

Requirements for initial release. Each maps to roadmap phases.

### Foundation

- [x] **FOUND-01**: Project compiles with Bevy 0.18 using `default-features = false` and custom feature set
- [x] **FOUND-02**: Plugin-per-subsystem architecture established (AssetLoader, World, CpuRasterizer, AsciiOutput, Physics, Character, Game)
- [x] **FOUND-03**: Coordinate system convention documented and enforced (Z is UP)
- [x] **FOUND-04**: ECS resource/entity mapping defined (SampleBuffer and AsciiCellGrid as Resources, instances as Entities)

### Asset Loading

- [x] **ASSET-01**: XP sprite files load correctly (gzip decompression, CP437 glyphs, column-major layout, 3+ layer semantics)
- [x] **ASSET-02**: XP layer semantics preserved (L0=colorkey/metadata, L1=height, L2+=visual, last layer swoosh merge)
- [x] **ASSET-03**: A3D terrain files load correctly (AS3D magic 0x44335341, 188-byte FilePatch, HEIGHT_SCALE=16)
- [x] **ASSET-04**: A3D world files load correctly (format version detection, 3 instance variants, LoadWorld/UpdateMesh/RebuildWorld order)
- [x] **ASSET-05**: AKM mesh files load correctly (Blender export format)
- [x] **ASSET-06**: Asset loaders integrate with Bevy AssetServer (async loading, Handle-based references)
- [x] **ASSET-07**: Golden-file tests validate parser output against known C++ reference data

### Rendering Pipeline

- [x] **REND-01**: SampleBuffer implemented with 2x supersampling and double-allocation for fast clear
- [x] **REND-02**: Bresenham line rasterization matches C++ output
- [x] **REND-03**: Barycentric triangle rasterization with duck-typed shader support
- [x] **REND-04**: 6-stage pipeline executes in order: CLEAR -> TERRAIN -> WORLD -> SHADOW -> REFLECTION -> RESOLVE
- [x] **REND-05**: Material system with auto_mat LUT (32KB, shade[4][16] elevation/diffuse lookup)
- [x] **REND-06**: RGB555 -> xterm-256 color quantization with correct projection/reflection scales
- [x] **REND-07**: RESOLVE stage produces correct AnsiCell output (2x2 downsample, per-cell glyph/color selection)
- [x] **REND-08**: Deferred sprite blit post-RESOLVE (painter's algorithm, far-to-near sort)
- [x] **REND-09**: Terrain shadow computation (64-bit bitmask per patch)
- [ ] **REND-10**: Rendering pipeline achieves 60fps at 240x135 ASCII resolution (1080p window) -- PARTIAL: measured 2026-12-23 with `cargo bench --bench render_bench` (LTO off, machine busy with other programs): `original_only` 11.7 ms median, every frame within 16.7 ms; default `combined` 15.4 ms median, about 80% of frames within 16.7 ms

### GPU Output

- [x] **GPU-01**: Bevy render plugin displays AsciiCellGrid using Mage Core 4-texture approach (char index, fg, bg, font atlas)
- [x] **GPU-02**: WGSL fullscreen shader composites glyphs with correct fg/bg colors
- [x] **GPU-03**: Font atlas loaded as Bevy PNG asset (CP437 16x16 glyph grid)
- [x] **GPU-04**: Correct Extract/Prepare/Render world pipeline with unconditional extraction
- [x] **GPU-05**: Window resize handled correctly (AsciiCellGrid dimensions update)

### Terrain System

- [x] **TERR-01**: Quadtree heightmap with HEIGHT_CELLS=4 (5x5 vertex grid per patch)
- [x] **TERR-02**: VISUAL_CELLS=8 material grid (8x8 cells per patch)
- [x] **TERR-03**: Quadtree propagates height bounds for frustum culling
- [x] **TERR-04**: Known C++ bugs fixed during port (TERRAIN-001 through TERRAIN-004)

### World System

- [x] **WRLD-01**: BSP tree with SAH-style construction
- [x] **WRLD-02**: 4 BSP node types supported (NODE, NODE_SHARE, LEAF, INST)
- [x] **WRLD-03**: Frustum-culled BSP traversal for rendering
- [x] **WRLD-04**: Instance flags functional (VISIBLE, USE_TREE, VOLATILE, SELECTED)

### Physics

- [x] **PHYS-01**: Sphere-based TOI sweep collision (face/edge/vertex tests)
- [x] **PHYS-02**: 15ms fixed timestep via Bevy FixedUpdate (max 10 substeps)
- [x] **PHYS-03**: Gravity, buoyancy, and impulse forces
- [x] **PHYS-04**: Grounded detection for character state transitions

### Character System

- [x] **CHAR-01**: Character state machine (idle, walk, run, attack, block, dead)
- [x] **CHAR-02**: 5D equipment sprite lookup (action x weapon x shield x helmet x armor x mount)
- [x] **CHAR-03**: Player input system (keyboard + mouse movement and actions)
- [x] **CHAR-04**: Animation system with frame timing

### Camera

- [x] **CAM-01**: Perspective camera with configurable FOV
- [x] **CAM-02**: Q/E rotation toggle (required by D004-D005)
- [x] **CAM-03**: Scene shift in sample-buffer space (multiplied by 2 per TRAP-R06)

### Effects

- [x] **FX-01**: Water rendering with reflective surface (reflection stage re-runs terrain+world below water plane)
- [x] **FX-02**: Perlin Z-perturbation for water ripple effect

### Physics & Character Polish (Phase 7.1)

- [x] **PHYS-FIX-01**: Camera position sync to player physics output
- [x] **CHAR-FIX-01**: Camera-relative movement and Block action wiring

### Audio

- [x] **AUD-01**: bevy_kira_audio integration with basic sound effect playback
- [x] **AUD-02**: 16-track audio mixer matching C++ engine architecture

### Networking

- [ ] **NET-01**: Basic client-server multiplayer (entity replication, position sync) -- NOT DONE: the running game never opened a connection
- [ ] **NET-02**: Binary protocol compatible with or inspired by C++ WebSocket protocol

### Game Systems

- [x] **GAME-01**: Game state machine (Loading -> Playing -> Paused)
- [x] **GAME-02**: Main menu with basic navigation
- [x] **GAME-03**: Weather effects (rain, snow particle systems)

### Audit Remediation

- [x] **AUDIT-01**: TextureView lifetime safety — persisted BindGroup must not hold references to dropped local TextureView objects (R04)
- [x] **AUDIT-02**: GameVec3 newtype wrapper — replace type alias with newtype to prevent silent coordinate space mixing (R08)
- [x] **AUDIT-03**: Parser robustness — checked_mul for sprite dimensions, is_finite for transform matrices (R10, R11)
- [x] **AUDIT-04**: GPU pipeline hardening — font atlas error logging, glyph index validation (R13, R16)
- [x] **AUDIT-05**: Plugin ordering integration test — verify cross-plugin resource dependencies don't break on init order (R09)

### Visual Quality

- [x] **VIS-01**: Alex Harri 6D shape-vector glyph matching integrated at RESOLVE stage (phased: auto_mat first, then 2D, then 6D)
- [x] **VIS-02**: Golden-file comparison of AnsiCell output against C++ reference (<1% cell difference threshold) -- `engine-port/tests/runtime_parity.rs`, at most 18 of 32,400 cells differ per frame. Needs the untracked meshes: run `engine-port/scripts/fetch_assets.sh`
- [x] **VIS-03**: Font system with CP437 glyphs (3 skins: grey, gold, pink)

> The requirements from here to the end of NPC Scripting describe the old phases 8 to 13. The scope that counts is [docs/PARITY.md](../docs/PARITY.md): everything the Classic runtime does.

### NPC AI and Combat

- [ ] **NPC-01**: SpatialGrid resource for dynamic entity spatial indexing
- [ ] **NPC-02**: Ray-vs-SpatialGrid and Ray-vs-BSP query API
- [ ] **NPC-03**: NpcBundle defining character archetype with PhysicsIO as Component
- [ ] **NPC-04**: EnemyGen spawn system with randomized equipment weights
- [ ] **NPC-05**: AI behavior including target selection and path chasing
- [ ] **NPC-06**: Stuck recovery logic (4-phase detection)
- [ ] **NPC-07**: Animation-driven melee hit detection (frame 21)
- [ ] **NPC-08**: NPC death lifecycle and respawn timers

### Inventory and Items

- [ ] **ITEM-01**: Item type catalog (ItemProto) loaded from data
- [ ] **ITEM-02**: Grid-based inventory UI with bitmask collision and directional navigation
- [ ] **ITEM-03**: Proximity-based pickup and dropping of world items
- [ ] **ITEM-04**: Equipment lifecycle updating 5D sprite lookup

### HUD and Interaction

- [ ] **HUD-01**: Status bars (HP/MP) rendered at bottom-left
- [ ] **HUD-02**: TalkBox (Chat UI) with world-space talk bubbles
- [ ] **HUD-03**: Minimap with height-sampled terrain and NPC dots
- [ ] **HUD-04**: Mouse-to-world unprojection for targeting and interaction

### Full Menu System

- [ ] **FMENU-01**: Hierarchical menu state machine and stack navigation
- [ ] **FMENU-02**: Background dithering and fade-in transitions
- [ ] **FMENU-03**: Level selection screen and settings persistence (JSON)
- [ ] **FMENU-04**: (Optional) Visual gamepad configuration UI

### Full Networking

- [ ] **FNET-01**: Authoritative entity snapshot replication (bevy_replicon)
- [ ] **FNET-02**: Server-validated combat protocol (Swing/Damage/Death)
- [ ] **FNET-03**: Global item ownership and SpatialGrid synchronization
- [ ] **FNET-04**: Input-based movement with client-side prediction and server reconciliation
- [ ] **FNET-05**: Lag compensation via ping measurement and remote interpolation

### NPC Scripting

- [ ] **SCRIPT-01**: Embedded Lua 5.4 runtime with sandboxed environment
- [ ] **SCRIPT-02**: NPC Script API exposing world data and movement commands
- [ ] **SCRIPT-03**: Script hot-reload system via asset directory watching

## v2 Requirements

Deferred to future release. Tracked but not in current roadmap.

### Editor

- **EDIT-01**: Port asciiid editor (11,500 lines, 7 edit modes, undo/redo)
- **EDIT-02**: MCP protocol for editor integration

### Platform

- **PLAT-01**: Web/WASM export
- **PLAT-02**: Mobile platform support (touch input adaptation)
- **PLAT-03**: Gamepad support via Bevy gamepad API

### Advanced

- **ADV-01**: Full 6D shape vectors if 2D proves insufficient (needs D040 performance data)
- **ADV-02**: BSP ancestor cleanup (D041 — collapse empty leaves after instance removal)
- **ADV-03**: Enemy spawner system (1,150 lines, depends on full character/combat system)
- **ADV-04**: Inventory system (3,100 lines, needs UI)

## Out of Scope

Explicitly excluded. Documented to prevent scope creep.

| Feature | Reason |
|---------|--------|
| GPU rasterization of 3D geometry | Breaks visual fidelity contract; CPU rasterizer produces specific per-sample data the resolve stage depends on (D003) |
| Custom engine from scratch | Bevy provides ECS, input, audio, windowing (D001) |
| Direct wgpu dependency | Access GPU through bevy_render only; avoids version conflicts |
| 1:1 C++ code translation | ECS architecture requires structural redesign; static mut and global pointers are anti-patterns |
| Bit-identical floating-point output | FMA/precision differences between C++ and Rust make this impossible; target perceptually identical (<1% cell diff) |

## Traceability

Which phases cover which requirements. Updated during roadmap creation.

| Requirement | Phase | Status |
|-------------|-------|--------|
| FOUND-01 | Phase 1 | Complete |
| FOUND-02 | Phase 1 | Complete |
| FOUND-03 | Phase 1 | Complete |
| FOUND-04 | Phase 1 | Complete |
| ASSET-01 | Phase 2 | Complete |
| ASSET-02 | Phase 2 | Complete |
| ASSET-03 | Phase 2 | Complete |
| ASSET-04 | Phase 2 | Complete |
| ASSET-05 | Phase 2 | Complete |
| ASSET-06 | Phase 2 | Complete |
| ASSET-07 | Phase 2 | Complete |
| GPU-01 | Phase 3 | Complete |
| GPU-02 | Phase 3 | Complete |
| GPU-03 | Phase 3 | Complete |
| GPU-04 | Phase 3 | Complete |
| GPU-05 | Phase 3 | Complete |
| AUDIT-01 | Phase 3.1 | Complete |
| AUDIT-02 | Phase 3.1 | Complete |
| AUDIT-03 | Phase 3.1 | Complete |
| AUDIT-04 | Phase 3.1 | Complete |
| AUDIT-05 | Phase 3.1 | Complete |
| REND-01 | Phase 4 | Complete |
| REND-02 | Phase 4 | Complete |
| REND-03 | Phase 4 | Complete |
| REND-04 | Phase 4 | Complete |
| REND-05 | Phase 4 | Complete |
| REND-06 | Phase 4 | Complete |
| REND-07 | Phase 4 | Complete |
| REND-10 | Phase 4 | Partial (default mode meets 16.7 ms at the median, not in every frame) |
| TERR-01 | Phase 5 | Complete |
| TERR-02 | Phase 5 | Complete |
| TERR-03 | Phase 5 | Complete |
| TERR-04 | Phase 5 | Complete |
| WRLD-01 | Phase 5 | Complete |
| WRLD-02 | Phase 5 | Complete |
| WRLD-03 | Phase 5 | Complete |
| WRLD-04 | Phase 5 | Complete |
| REND-08 | Phase 5 | Complete |
| REND-09 | Phase 5 | Complete |
| CAM-01 | Phase 5 | Complete |
| CAM-02 | Phase 5 | Complete |
| CAM-03 | Phase 5 | Complete |
| VIS-02 | Phase 5 | Complete |
| PHYS-01 | Phase 6 | Complete |
| PHYS-02 | Phase 6 | Complete |
| PHYS-03 | Phase 6 | Complete |
| PHYS-04 | Phase 6 | Complete |
| CHAR-01 | Phase 6 | Complete |
| CHAR-02 | Phase 6 | Complete |
| CHAR-03 | Phase 6 | Complete |
| CHAR-04 | Phase 6 | Complete |
| FX-01 | Phase 6 | Complete |
| FX-02 | Phase 6 | Complete |
| PHYS-FIX-01 | Phase 7.1 | Complete |
| CHAR-FIX-01 | Phase 7.1 | Complete |
| AUD-01 | Phase 7 | Complete |
| AUD-02 | Phase 7 | Complete |
| NET-01 | Phase 8 | Pending |
| NET-02 | Phase 8 | Pending |
| GAME-01 | Phase 7 | Complete |
| GAME-02 | Phase 7 | Complete |
| GAME-03 | Phase 7 | Complete |
| VIS-01 | Phase 7 | Complete |
| VIS-03 | Phase 7 | Complete |
| NPC-01 | Phase 8 | Pending |
| NPC-02 | Phase 8 | Pending |
| NPC-03 | Phase 8 | Pending |
| NPC-04 | Phase 8 | Pending |
| NPC-05 | Phase 8 | Pending |
| NPC-06 | Phase 8 | Pending |
| NPC-07 | Phase 8 | Pending |
| NPC-08 | Phase 8 | Pending |
| ITEM-01 | Phase 9 | Pending |
| ITEM-02 | Phase 9 | Pending |
| ITEM-03 | Phase 9 | Pending |
| ITEM-04 | Phase 9 | Pending |
| HUD-01 | Phase 10 | Pending |
| HUD-02 | Phase 10 | Pending |
| HUD-03 | Phase 10 | Pending |
| HUD-04 | Phase 10 | Pending |
| FMENU-01 | Phase 11 | Pending |
| FMENU-02 | Phase 11 | Pending |
| FMENU-03 | Phase 11 | Pending |
| FMENU-04 | Phase 11 | Pending |
| FNET-01 | Phase 12 | Pending |
| FNET-02 | Phase 12 | Pending |
| FNET-03 | Phase 12 | Pending |
| FNET-04 | Phase 12 | Pending |
| FNET-05 | Phase 12 | Pending |
| SCRIPT-01 | Phase 13 | Pending |
| SCRIPT-02 | Phase 13 | Pending |
| SCRIPT-03 | Phase 13 | Pending |

**Coverage:**
- v1 requirements: 87 total
- Mapped to phases: 87
- Unmapped: 0

---
*Requirements defined: 2026-02-20*
*Last updated: 2026-02-20 after roadmap creation*
