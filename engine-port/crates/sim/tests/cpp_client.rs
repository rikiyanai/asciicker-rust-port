//! The real C++ game as a client of the Rust server. Build it with
//! `scripts/cp437_reference/build_server.sh` and then `build_client.sh`, and run this with
//! `ASCIICKER_CPP_SERVER=<folder of client.exe> cargo test -p asciicker-sim --test cpp_client -- --ignored`.

#[path = "common/cpp_client.rs"]
mod common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use asciicker_sim::catalog::item_id;
use asciicker_sim::client::*;
use asciicker_sim::map_data::{MapData, MapItem};
use asciicker_sim::movement::{Area, Soup, Surroundings, TerrainPatch};
use asciicker_sim::protocol::*;
use asciicker_sim::transport::*;
use common::*;

/// The ground of the small map that the C++ client loads.
const GROUND: u16 = 57;
const BLOCK: [f32; 3] = [-2.8, -69.0, GROUND as f32];

struct Flat;

impl Surroundings for Flat {
    fn collect(&self, area: &Area, soup: &mut Soup) {
        let range = |axis: usize| {
            let patch = |at: f64| (at / 8.0).floor() as i32;
            patch(area.center[axis] - area.reach[axis])
                ..=patch(area.center[axis] + area.reach[axis])
        };
        for y in range(1) {
            for x in range(0) {
                soup.add_patch(&TerrainPatch {
                    corner: [x * 8, y * 8],
                    heights: &[[GROUND; 5]; 5],
                    visual: &[[0; 8]; 8],
                    diag: 0,
                });
            }
        }
    }

    fn terrain_height(&self, _x: f32, _y: f32) -> Option<f32> {
        Some(GROUND.into())
    }

    fn ground_below(&self, _x: f64, _y: f64) -> Option<f32> {
        Some(GROUND.into())
    }
}

fn map() -> MapData {
    MapData {
        items: vec![MapItem {
            definition: 420,
            style: 0,
            pos: BLOCK,
            story_id: -1,
        }],
        ..MapData::default()
    }
}

#[test]
#[ignore = "needs the C++ client"]
fn a_cpp_and_a_rust_player_meet() {
    let mut host = Host::start(4, Limits::default(), map(), Arc::new(Flat));
    let mut ann = CppClient::start(&host, "Ann", "witch", "blocks.a3d");
    play_until(
        &mut host,
        &mut [&mut ann],
        None,
        90,
        "Ann joins",
        |cpp, _| cpp[0].is_playing(),
    );
    let start = ann.report.pos;
    assert_eq!(ann.report.me[0], 0);
    assert_eq!(ann.report.me[3], 100);
    assert!(distance(start, [-2.8, -73.6, 0.0]) < 0.1, "{start:?}");
    // The C++ game takes what lies near by itself, but not a placed block.
    let owner = |cpp: &CppClient| cpp.report.items.values().next().unwrap()[1];
    let flags = |cpp: &CppClient| cpp.report.items.values().next().unwrap()[2];
    play_until(
        &mut host,
        &mut [&mut ann],
        None,
        5,
        "the pickup",
        |cpp, _| owner(cpp[0]) == 0,
    );
    // U holds what is chosen in the open inventory.
    ann.press("b");
    ann.press("u");
    play_until(&mut host, &mut [&mut ann], None, 5, "holding", |cpp, _| {
        flags(cpp[0]) & item_state::EQUIPPED != 0
    });
    ann.press("b");
    // The companion may stand in the way; then somewhere else.
    for step in 0.. {
        assert!(step < 10, "no place for the block");
        ann.press("p");
        let begin = Instant::now();
        play_until(
            &mut host,
            &mut [&mut ann],
            None,
            5,
            "an answer",
            |cpp, _| {
                flags(cpp[0]) & item_state::PLACED != 0
                    || begin.elapsed() > Duration::from_millis(500)
            },
        );
        if flags(&ann) & item_state::PLACED != 0 {
            break;
        }
        let from = ann.report.pos;
        ann.tell("down d");
        play_until(&mut host, &mut [&mut ann], None, 5, "a step", |cpp, _| {
            distance(cpp[0].report.pos, from) > 4.0
        });
        ann.tell("up d");
    }
    let begin = Instant::now();
    play_until(
        &mut host,
        &mut [&mut ann],
        None,
        5,
        "the block stays",
        |cpp, _| {
            assert_eq!(owner(cpp[0]), NOBODY);
            begin.elapsed() > Duration::from_millis(2500)
        },
    );

    let mut bob = RustClient::join(&host, "Bob");
    play_until(
        &mut host,
        &mut [&mut ann],
        Some(&mut bob),
        10,
        "Bob joins",
        |cpp, bob| {
            *bob.unwrap().session.phase() == Phase::Playing
                && cpp[0]
                    .report
                    .players
                    .get(&1)
                    .is_some_and(|bob| bob.0 == 101)
        },
    );
    assert_eq!(ann.report.players[&1].2, "Bob");
    let world = bob.session.world();
    assert_eq!(world.name(0), Some("Ann"));
    assert_eq!(world.appearance(0).unwrap().subject_key, "witch_player");
    let placed = world.items().next().unwrap();
    assert_ne!(placed.state_flags & item_state::PLACED, 0);
    // Their companions.
    assert_eq!(ann.report.npcs.len(), 2);

    // Ann runs by a key of the C++ game.
    let start = ann.report.pos;
    ann.tell("down w");
    play_until(
        &mut host,
        &mut [&mut ann],
        Some(&mut bob),
        10,
        "Ann runs",
        |cpp, bob| {
            let seen = bob.unwrap().session.world().actor(0).unwrap();
            distance(seen.state.pos, start) > 20.0 && distance(cpp[0].report.pos, start) > 20.0
        },
    );
    ann.tell("up w");
    ann.tell("down space");
    play_until(
        &mut host,
        &mut [&mut ann],
        Some(&mut bob),
        5,
        "Ann jumps",
        |_, bob| {
            bob.unwrap().session.world().actor(0).unwrap().state.pos[2] > f32::from(GROUND) + 40.0
        },
    );
    ann.tell("up space");
    // Bob runs, and the C++ game sees it.
    let bob_start = ann.report.players[&1].1;
    bob.control.force = [0.0, 1.0, 0.0];
    play_until(
        &mut host,
        &mut [&mut ann],
        Some(&mut bob),
        10,
        "Bob runs",
        |cpp, _| distance(cpp[0].report.players[&1].1, bob_start) > 20.0,
    );
    bob.control.force = [0.0; 3];
    let begin = Instant::now();
    play_until(
        &mut host,
        &mut [&mut ann],
        Some(&mut bob),
        5,
        "rest",
        |_, _| begin.elapsed() > Duration::from_millis(1500),
    );
    let at = |id: u16| bob.session.world().actor(id).unwrap().state.pos;
    assert!(distance(ann.report.pos, at(0)) < 0.5);
    assert!(distance(ann.report.players[&1].1, at(1)) < 0.5);

    // Talk in both directions, and another skin.
    bob.session.say(b"hello Ann");
    ann.press("tab");
    ann.tell("type hi Bob");
    ann.press("tab");
    play_until(
        &mut host,
        &mut [&mut ann],
        Some(&mut bob),
        5,
        "talk",
        |cpp, bob| {
            cpp[0].said.contains(&(1, "hello Ann".into()))
                && bob
                    .unwrap()
                    .news
                    .iter()
                    .any(|news| matches!(news, News::Said { id: 0, text, .. } if text == b"hi Bob"))
        },
    );
    // The game has opened the next talk box; an empty one is closed.
    ann.press("tab");
    ann.press("k");
    play_until(
        &mut host,
        &mut [&mut ann],
        Some(&mut bob),
        5,
        "Ann's skin",
        |_, bob| {
            let look = bob.unwrap().session.world().appearance(0).unwrap();
            look.subject_key != "witch_player"
        },
    );
    bob.session.next_skin();
    play_until(
        &mut host,
        &mut [&mut ann],
        Some(&mut bob),
        5,
        "Bob's skin",
        |cpp, _| cpp[0].report.players[&1].0 == 102,
    );

    ann.tell("quit");
    play_until(
        &mut host,
        &mut [&mut ann],
        Some(&mut bob),
        5,
        "Ann leaves",
        |cpp, bob| cpp[0].end.is_some() && bob.unwrap().session.world().actor(0).is_none(),
    );
    assert_eq!(ann.end.as_deref(), Some("@left"));
}

/// Steps and pillars are additions of the Rust game.
#[test]
#[ignore = "needs the C++ client"]
fn a_cpp_player_bears_items_that_it_does_not_know() {
    const UNKNOWN: [u16; 2] = [item_id::STEPS, item_id::PILLAR];
    let items = UNKNOWN.map(|definition| MapItem {
        definition,
        style: 0,
        pos: BLOCK,
        story_id: i32::from(definition),
    });
    let map = MapData {
        items: items.into(),
        ..MapData::default()
    };
    let mut host = Host::start(4, Limits::default(), map, Arc::new(Flat));
    let mut ann = CppClient::start(&host, "Ann", "witch", "blocks.a3d");
    play_until(
        &mut host,
        &mut [&mut ann],
        None,
        90,
        "Ann joins",
        |cpp, _| cpp[0].is_playing() && cpp[0].report.items.len() == 2,
    );
    let mut bob = RustClient::join(&host, "Bob");
    play_until(
        &mut host,
        &mut [&mut ann],
        Some(&mut bob),
        10,
        "Bob joins",
        |_, bob| bob.unwrap().session.me().is_some(),
    );
    for id in UNKNOWN {
        bob.session.pick_up(id);
    }
    for id in UNKNOWN {
        bob.session.use_item(id);
        let is_placed = |cpp: &CppClient| cpp.report.items[&id][2] & item_state::PLACED != 0;
        for step in 0.. {
            assert!(step < 10, "no place for {id}");
            bob.session.place_item(id, 0.0);
            let begin = Instant::now();
            play_until(
                &mut host,
                &mut [&mut ann],
                Some(&mut bob),
                5,
                "an answer",
                |cpp, _| is_placed(cpp[0]) || begin.elapsed() > Duration::from_millis(500),
            );
            if is_placed(&ann) {
                break;
            }
            bob.control.force = [1.0, 0.0, 0.0];
            let begin = Instant::now();
            play_until(
                &mut host,
                &mut [&mut ann],
                Some(&mut bob),
                5,
                "a step",
                |_, _| begin.elapsed() > Duration::from_millis(400),
            );
            bob.control.force = [0.0; 3];
        }
        assert_eq!(ann.report.items[&id][0], id);
    }
    // It plays on beside them, looks at its inventory and tries to take them.
    let start = ann.report.pos;
    for key in ["b", "b", "1", "2"] {
        ann.press(key);
    }
    ann.tell("down s");
    let begin = Instant::now();
    play_until(
        &mut host,
        &mut [&mut ann],
        Some(&mut bob),
        10,
        "Ann runs",
        |_, bob| {
            let seen = bob.unwrap().session.world().actor(0).unwrap();
            distance(seen.state.pos, start) > 10.0 && begin.elapsed() > Duration::from_secs(3)
        },
    );
    assert_eq!(ann.end, None);
    assert!(ann.is_playing());
}

#[test]
#[ignore = "needs the C++ client"]
fn a_cpp_player_answers_pings_and_is_refused_and_dropped() {
    let limits = Limits {
        ping: Duration::from_millis(300),
        // The client connects before it loads its sprites, and answers only after that.
        idle: Duration::from_secs(10),
        ..Limits::default()
    };
    let mut host = Host::start(2, limits, map(), Arc::new(Flat));
    let mut ann = CppClient::start(&host, "Ann", "", "blocks.a3d");
    play_until(
        &mut host,
        &mut [&mut ann],
        None,
        90,
        "Ann joins",
        |cpp, _| cpp[0].is_playing(),
    );
    let refused = Some("@refused".to_owned());
    let mut other = CppClient::start(&host, "Ann", "", "blocks.a3d");
    play_until(
        &mut host,
        &mut [&mut other, &mut ann],
        None,
        10,
        "the same name",
        |cpp, _| cpp[0].end.is_some(),
    );
    assert_eq!(other.end, refused);
    // Her place is only free again once the server has seen the end of the connection.
    drop(other);
    let begin = Instant::now();
    play_until(&mut host, &mut [&mut ann], None, 5, "leaving", |_, _| {
        begin.elapsed() > Duration::from_secs(1)
    });
    let mut bob = CppClient::start(&host, "Bob", "", "blocks.a3d");
    play_until(
        &mut host,
        &mut [&mut bob, &mut ann],
        None,
        90,
        "Bob joins",
        |cpp, _| cpp[0].is_playing(),
    );
    let mut third = CppClient::start(&host, "Eve", "", "blocks.a3d");
    play_until(
        &mut host,
        &mut [&mut third, &mut ann, &mut bob],
        None,
        10,
        "full",
        |cpp, _| cpp[0].end.is_some(),
    );
    assert_eq!(third.end, refused);

    // Longer than a silent client may stay.
    let begin = Instant::now();
    play_until(
        &mut host,
        &mut [&mut ann, &mut bob],
        None,
        15,
        "waiting",
        |cpp, _| {
            assert_eq!([&cpp[0].end, &cpp[1].end], [&None, &None]);
            begin.elapsed() > Duration::from_secs(12)
        },
    );
    assert_eq!(ann.report.players[&1].2, "Bob");
    assert_eq!(bob.report.players[&0].2, "Ann");

    // Who loses the connection starts the game again: it does not connect a second time by itself.
    drop(ann);
    play_until(
        &mut host,
        &mut [&mut bob],
        None,
        10,
        "Ann's end",
        |cpp, _| cpp[0].report.players.is_empty(),
    );
    let mut ann = CppClient::start(&host, "Ann", "", "blocks.a3d");
    play_until(
        &mut host,
        &mut [&mut ann, &mut bob],
        None,
        90,
        "Ann comes back",
        |cpp, _| cpp[0].is_playing() && !cpp[1].report.players.is_empty(),
    );
    assert_eq!(bob.report.players[&0].2, "Ann");

    // Both games end. One whose send fails first frees its server in the middle of a frame and
    // crashes, which is a bug of the C++ client.
    drop(host);
    let begin = Instant::now();
    for client in [&mut ann, &mut bob] {
        while client.process.try_wait().unwrap().is_none() {
            assert!(begin.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// The C++ game knows no creatures. It shows one that hunts as an enemy, and goes on with one that
/// lives after it was beaten.
#[test]
#[ignore = "needs the C++ client"]
fn a_cpp_player_beats_a_wild_spider() {
    const WILD_SPIDER: u16 = 433;
    let [x, y, z] = BLOCK;
    let item = |definition, pos| MapItem {
        definition,
        style: 0,
        pos,
        story_id: -1,
    };
    let map = MapData {
        items: vec![
            item(item_id::SWORD, [x, y - 4.6, z]),
            item(WILD_SPIDER, [x + 40.0, y, z]),
        ],
        ..MapData::default()
    };
    let mut host = Host::start(4, Limits::default(), map, Arc::new(Flat));
    let mut ann = CppClient::start(&host, "Ann", "adventurer", "blocks.a3d");
    let is_wild = |(state, _): &([i64; 2], [f32; 3])| *state == [i64::from(life::ALIVE), 10];
    let begins = |cpp: &[&mut CppClient], _: Option<&RustClient>| {
        cpp[0].is_playing() && cpp[0].report.npcs.values().any(is_wild)
    };
    play_until(&mut host, &mut [&mut ann], None, 90, "Ann joins", begins);
    let npcs = &ann.report.npcs;
    let (&spider, _) = npcs.iter().find(|(_, npc)| is_wild(npc)).unwrap();

    // Her health, and that of the spider.
    let mut seen = vec![[100, 10]];
    let mut look = |cpp: &CppClient| {
        let ([alive, hp], _) = cpp.report.npcs[&spider];
        assert_eq!(alive, i64::from(life::ALIVE));
        let now = [cpp.report.me[3], hp];
        if seen.last() != Some(&now) {
            seen.push(now);
        }
        now
    };
    let bite = |cpp: &[&mut CppClient], _: Option<&RustClient>| look(cpp[0])[0] < 100;
    play_until(&mut host, &mut [&mut ann], None, 20, "a bite", bite);
    // She takes the sword by herself, but maybe not before the bite.
    let has_sword = |cpp: &[&mut CppClient], _: Option<&RustClient>| {
        look(cpp[0]);
        let mut items = cpp[0].report.items.values();
        items.any(|item| item[..2] == [item_id::SWORD, 0])
    };
    play_until(&mut host, &mut [&mut ann], None, 10, "sword", has_sword);

    let begin = Instant::now();
    while look(&ann)[1] == 10 {
        assert!(begin.elapsed().as_secs() < 30, "it is not beaten");
        ann.press("enter");
        let step = Instant::now();
        play_until(&mut host, &mut [&mut ann], None, 5, "a blow", |cpp, _| {
            look(cpp[0]);
            step.elapsed() > Duration::from_millis(100)
        });
    }
    let [health, _] = look(&ann);
    // Three times as long as it takes from one bite to the next.
    let step = Instant::now();
    play_until(&mut host, &mut [&mut ann], None, 5, "peace", |cpp, _| {
        assert_eq!(look(cpp[0]), [health, 50]);
        step.elapsed() > Duration::from_secs(3)
    });
    assert!(ann.is_playing() && ann.end.is_none());
    println!("health of Ann and the spider: {seen:?}");
}
