# Creatures

Animals that walk around on a map and that players ride. A new one is an entry in a data file, not code. They come from
the Y92 repository (`asciicker-Y9-2`, commits `9bd452de6` and `d74d96718`; the spiders are older and were read at
`02753aac`), whose names, colors, sizes and speeds they have.

## What a creature is

`engine-port/crates/sim/creatures.json` holds one entry for each and is built into the program, like
[structures](STRUCTURES.md).

| Field | Meaning |
|---|---|
| `name`, `item`, `mount`, `skin`, `profile` | Its numbers on the wire. Never used again for something else |
| `ridden` | `pace`: times the speed on foot. `turn`: degrees it turns in a tick at most |
| `roaming` | The same while nobody rides it. Without it, it waits where it is |
| `rider_fights` | Whether its rider can strike and shoot |
| `lives_on`, `from_start` | The maps, by file name, on which one is there from the beginning, and where, counted from the start: the original map and CASTLE ISLAND. The original map is what Y92 calls `game_map_y8`; here a file with that name is another map, ROCKET |
| `wild` | What it is like until somebody beats it, see below: another `skin` and `profile`, the color of its `eye`, `health`, `pace`, how far it sees (`sight`) and bites (`reach`), `damage`, and `rest` in ticks after a bite |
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
- Nobody can hurt them, and they hurt nobody, apart from wild ones.
- C++ clients do not know them and show the red marker instead. A C++ player can fight the wild one and sees that it lives
  on (`a_cpp_player_beats_a_wild_spider` in `crates/sim/tests/cpp_client.rs`, with the real client). On the original map
  it shows all four where they are and takes none by itself (`a_cpp_player_visits_the_creatures_of_the_map` in
  `tests/cpp_client_on_map.rs`).

The dark spider is wild. It has red eyes, starts out of sight of those who enter the game, and goes for the nearest player
on foot within 47, slower than they walk. It bites for 8 points every 0.9 s. It leaves riders alone. Whoever takes its 10
points of health, with a sword or a crossbow, has not killed it: it stays, dark and tame, and can be ridden like the
silver one, until the world starts anew. Without anybody to hunt it stands where it is, as in Y92, also near the start if
it followed somebody there. Those who join or come back have 5 seconds in which it does not see them.

## Different from Y92

- The rider does not fight, as in Y92, but nothing else of the game rules changes for them: enemies follow riders.
- Y92 draws them with the graphics card at the size of its cells. Here they are lines in the cells of this game.
- Spiders have the characters of Y92: steep strokes, `^` for knees, and a body that depends on their size on the screen.
  Their feet follow the rules of the beetle's, with the reach, stride and height of a spider.
- Distances are longer here by a factor of about 3.9, and creatures that roam cover as much more in the same time. Those
  who ride and those who hunt have the speeds of Y92 compared with walking, which is faster here.
- A spider is as large beside a person as there, and its bite reaches as far as that says, 4.1.
  Every weapon hits it from 6.4, as in Y92, where a sword reaches 1.55 times as far as the bite: a sword reaches a person
  only from 3.5. The rider sits on the
  back that is drawn, not on the hull of the 3D model above it.
