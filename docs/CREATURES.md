# Creatures

Animals that walk around on a map and that players ride. A new one is an entry in a data file, not code. They come from
the Y92 repository (`asciicker-Y9-2`, commits `9bd452de6` and `d74d96718`), whose names, colors, sizes and speeds they
have.

## What a creature is

`engine-port/crates/sim/creatures.json` holds one entry for each and is built into the program, like
[structures](STRUCTURES.md).

| Field | Meaning |
|---|---|
| `name`, `item`, `mount`, `skin`, `profile` | Its numbers on the wire. Never used again for something else |
| `ridden` | `pace`: times the speed on foot. `turn`: degrees it turns in a tick at most |
| `roaming` | The same while nobody rides it |
| `rider_fights` | Whether its rider can strike and shoot |
| `lives_on`, `from_start` | The maps, by file name, on which one is there from the beginning, and where, counted from the start: the original map and CASTLE ISLAND. The original map is what Y92 calls `game_map_y8`; here a file with that name is another map, ROCKET |
| `figure` | Its body: lengths in parts of `size`, legs with their place, reach and step, and colors of each part |

A map can also have one anywhere as an item with the number `item`.

There are no pictures. `src/actors/rig.rs` moves the legs, which stand on the ground wherever it is while the body goes
on, and `src/render/figure.rs` draws the body as lines of characters. The small pictures of the item strip and the
inventory are drawn from the same figure when the game starts. The figures are compared with `tests/golden/creatures.txt`,
and `CREATURE_PICTURES=folder cargo test --test creature_pictures -- --ignored` writes pictures of them with riders.

Riders sit as they do on the wolf, without the wolf: that is the option `hides_mount` of a pose in
`assets/sprites/gear/gear.json`. So every skin that can ride a wolf can ride them, in all its gear.

## How they behave

- Free ones roam within 31 of the place where they were put, rest now and then, and stop while a player is within 12.5.
- Players mount them on purpose: `1` to `9`, or a click. Walking into them does nothing.
- They walk where the head points, turn slowly, do not jump and do not go into deep water.
- `U` gets off. The creature stays there and roams around that place. The same happens if the rider dies, leaves the
  game or takes another mount.
- Nobody can hurt them, and they hurt nobody.
- C++ clients do not know them and show the red marker instead.

## Different from Y92

- The rider does not fight, as in Y92, but nothing else of the game rules changes for them: enemies follow riders.
- Y92 draws them with the graphics card at the size of its cells. Here they are lines in the cells of this game.
