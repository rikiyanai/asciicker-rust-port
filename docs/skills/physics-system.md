---
name: physics-system
description: Use when working with the sphere-based collision detection and physics integration in Asciicker. Covers force accumulation, collision sweep, and grounded detection.
---

# Skill: Physics System

Sphere-based collision and movement integration for ASCII characters.

## Key Files

| File | Lines | Purpose |
|------|-------|---------|
| `physics.cpp` | ~2350 | Collision detection, force integration |
| `physics.h` | ~120 | PhysicsIO interface, public API |

## Collision Model

- **Character shape:** 1.0 unit radius sphere
- **Geometry sources:** Terrain heightfield (quadtree) + World meshes (BSP tree)
- **Detection method:** Time-of-impact (TOI) sweep
- **Response:** Velocity reflection with friction/restitution

## PhysicsIO Pattern

Decouples game logic from physics internals:

```
Game fills INPUT fields → Animate() → Physics fills OUTPUT fields → Game reads
```

**Input fields:** `x_force`, `y_force`, `z_force`, `torque`, `jump`, `fly`, `water`

**Output fields:** `pos[3]`, `yaw`, `player_dir`, `player_stp`, `grounded`, `dt`

**IO fields:** `x_impulse`, `y_impulse` (accumulated and drained)

## Collision Algorithm (3 Tests)

1. **Face collision** - Plane intersection + barycentric containment
2. **Edge collision** - Sphere-vs-line-segment (if face fails)
3. **Vertex collision** - Sphere-vs-sphere (if edge fails)

## Physics Constants

| Constant | Value |
|----------|-------|
| Gravity | 0.78 per 60 Hz frame |
| Timestep | 15ms fixed (~66 Hz) |
| Limit of the squared speed (air) | 27 |
| Limit of the squared speed (water) | 10 |
| Max substeps | 10 per frame |

## Known Traps

### TRAP-P01: TOI Return Convention
TOI >= 2 means "no collision" (not a valid time value). Code compares `toi < earliest_toi` where `earliest_toi` starts at 2.0.

### TRAP-P02: Grounded Detection Threshold
`accum_contact_z >= 1.0` determines grounded state. This accumulates upward normals across substeps, not a single collision.

### TRAP-P03: Sphere Space Scaling
All collision math happens in "sphere space" (scaled by 1/radius). Forgetting to transform vertices produces wrong collision results.

### TRAP-P04: Water Modifies Gravity
When `water > pos[2]`, gravity is reduced by buoyancy. Physics behavior changes dramatically at water boundary.

### TRAP-P05: Jump Flag is Consumed
Game sets `io.jump = true`, physics sets it to `false` when applied. Holding jump button requires game to re-set it each frame.

## Key Functions

```cpp
int Animate(Physics* phys, uint64_t stamp, PhysicsIO* io, const SpriteReq* req, bool me);
Physics* CreatePhysics(Terrain* t, World* w, float pos[3], float dir, float yaw, uint64_t stamp);
void DeletePhysics(Physics* phys);
void SetPhysicsPos(Physics* phys, float pos[3], float vel[3]);
```

## Port Considerations

- **Complexity:** ~2350 lines of collision math
- **Dependencies:** Terrain (quadtree) + World (BSP) queries
- **Rust approach:** Port as-is with traits for geometry queries

---

## Bevy Mapping

### PhysicsIO as Resource

`PhysicsIO` is a Bevy `Resource`, NOT a Component. The player has exactly one physics state. For NPCs, each NPC entity has its own `PhysicsIO` as a Component — but the physics LOGIC is still a plain Rust function, not a separate system per NPC.

### FixedUpdate Schedule

The physics `animate` function runs in Bevy's `FixedUpdate` schedule (default 64 Hz, matching C++ 15ms timestep of ~66 Hz). This ensures deterministic physics regardless of render framerate.

**Schedule placement:**
```
PreUpdate      -> Input accumulation (accumulate_player_input writes PhysicsIO forces)
FixedUpdate    -> move_player (calls physics::step::step: turns, moves and collides)
PostUpdate     -> sync_camera_to_player (position and yaw), sync positions to Transform components, then render
```

### Collision and Forces as Plain Rust Functions

The collision detection (`sphere_vs_face`, `sphere_vs_edge`, `sphere_vs_vertex`) and the parts of a step (`turn`, `walk`, `rise_or_sink`, `sweep` in `step.rs`) are **plain Rust functions**, NOT separate Bevy systems.

**Rationale:**
- If collision and forces were separate systems, they would fight over mutable access to velocity and position fields
- Bevy cannot parallelize them anyway (they read and write the same data)
- The C++ `Animate()` is one function that calls collision and force subfunctions — the Rust port mirrors this
- Splitting into systems would require `SystemParam` gymnastics to share mutable state, adding complexity for zero benefit

### C++ to Bevy Mapping Table

| C++ Construct | Bevy Target | Rationale |
|---------------|-------------|-----------|
| `Physics*` (opaque handle) | `Resource` (`PhysicsState`) for player | Single player physics |
| `PhysicsIO` struct | `Resource` (`PhysicsIO`) for player; `Component` for NPCs | Input/output decoupling pattern preserved |
| `Animate()` function | `step()` in `step.rs`, called by `move_player` in `FixedUpdate` | One system, calls plain Rust functions |
| Forces in `Animate()` | `walk()`, `rise_or_sink()`, `take_impulse()` | Called from `step()` |
| `collision.cpp` sweep tests | Plain Rust functions in `collision.rs` | Called from `step()`, not separate systems |
| `SoupItem` triangle array | Plain Rust `Vec<SoupItem>` (local to a step) | Temporary geometry collection, not a Resource |
| Terrain geometry query | `collect_terrain_triangles()` | Reads `Res<RuntimeTerrain>` immutably |
| World geometry query | `collect_world_triangles()` | Reads `Res<RuntimeWorld>` immutably |
| `CreatePhysics()` / `DeletePhysics()` | Entity spawn/despawn with physics components | Lifecycle managed by ECS |

### Borrow Pattern

`step(state, io, &Surroundings { terrain, world, meshes }, time_us)` borrows the surroundings immutably and the state and input mutably. It needs no Bevy app, so tests and benchmarks call it directly.

### TRAP: Do NOT Make Physics a Per-Entity System (Yet)

For Phase 6 (single player), physics is one `Resource`. When NPC physics is added (Phase 7), each NPC gets `PhysicsIO` as a `Component`, and the animate system becomes:

```rust
fn animate_npcs_system(
    mut query: Query<&mut PhysicsIO, With<Npc>>,
    terrain: Res<RuntimeTerrain>,
    world: Res<RuntimeWorld>,
    time: Res<Time>,
) {
    for mut io in &mut query {
        animate_single(&mut io, &terrain, &world, time.delta_secs());
    }
}
```

The collision math is identical — only the data source changes from `ResMut<PhysicsIO>` to `Query<&mut PhysicsIO>`.
