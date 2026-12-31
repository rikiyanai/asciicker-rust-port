# Shared equipment and source verification

Hat 440, wand 441 and broom item 442 (mount 972) are wearable by Adventurer,
Wallace, Grandma, Dracula, Witch and Cooker. The hat replaces the head slot, the wand
replaces the weapon slot, and the broom uses the existing flying-mount physics.
Ordinary armor and shields remain composable. The Moon and the other demo maps
lay the same pickups at the same coordinates in both ports.

Cooker's complete stove, antenna, gloves and locked casters come from its own
figure generator in scripts/figures. Its broom poses never use a humanoid body.
Normal figure XP stays unchanged; the new rider sources and equipment contacts
are authored content. A wand attack on skis retains the native ski/pole layers.

The authority is the C++ server's actual catalog/runtime enumeration, not the
list of authored profiles. `check_published_looks` resolves that independently
emitted keyset with the Rust appearance compiler. The CP437 compiler rejects a
missing exact key, missing source layer ownership or changed source bytes.

Native XP sources are authored by `scripts/equipment/build_equipment.py`.
The production compositor combines separate body, wearable and rear/front mount
layers; the loose inventory broom is not used as a rider image. Death keeps its
own frames. The Witch's original painted hat is masked only at measured,
source-hash-bound cells when a replacement hat is worn.

The canonical authoring instructions are `/y92-sprite-authoring-guide` in the
private skills repository. Original UV/body-region authority is the public
[XP Sprite Inspector](https://github.com/rikiyanai/AsciickerY92-normalized-xp-sprite-inspector).
`equipment/source-contract.json` supplies native viewer annotations only and
explicitly has `authority: false`. It does not amend the frozen upstream ledger
or grant human approval to new artwork.

To review the native sources, run the real source-layer viewer:

```
cargo run -p asciicker-viewer --example review_sources -- assets/sprites/equipment assets/sprites/equipment/source-contract.json /tmp/equipment-viewer
```

To validate both compilers together, first run the peer C++ repository's
`scripts/dump_actor_visual_reachability.py`, then from engine-port:

```
cargo run -p asciicker-sim --example check_published_looks -- /path/to/cp437/assets/actor_visual_profiles/current/server_reachable_keys.json
cargo run --example export_equipment -- /path/to/cp437/assets/actor_visual_profiles/current/server_reachable_keys.json /tmp/native-equipment
python scripts/equipment/sync_cp437.py --cp437 /path/to/cp437 --recipes /tmp/native-equipment/recipes.json
```

Commit the Rust source before syncing: CP437 records that source revision and
source hashes. CP437 then compiles its own source-owned XP data; exported Rust
rendered cells are independent test oracles, not production visual inputs.
A source/compiler check does not substitute for headed gameplay verification.
The new spell uses weapon-owned projectile identity and glyph/color/trail data;
it does not introduce a wand-specific renderer branch.
