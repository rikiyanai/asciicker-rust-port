//! Every message must have the bytes that the C++ structs have, see
//! `scripts/cp437_reference/record_net.cpp`. There, field number n of a message holds a value
//! made from n, so a field at a wrong place or of a wrong type shows.

use std::collections::BTreeMap;
use std::path::PathBuf;

use asciicker_sim::protocol::*;

fn golden(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/golden/net")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn samples(product: &str) -> BTreeMap<String, Vec<u8>> {
    golden(&format!("{product}/samples.txt"))
        .lines()
        .map(|line| {
            let (name, hex) = line.split_once(' ').unwrap();
            let bytes = (0..hex.len())
                .step_by(2)
                .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
                .collect();
            (name.to_owned(), bytes)
        })
        .collect()
}

// The fill rules of the recorder.
fn whole(n: u16) -> u16 {
    100 * n + 23
}
fn long(n: u16) -> u32 {
    whole(n).into()
}
fn huge(n: u16) -> u64 {
    whole(n).into()
}
fn signed(n: i16) -> i16 {
    -100 * n - 23
}
fn real(n: u16) -> f32 {
    -0.25 + 10.0 * f32::from(n)
}
fn reals<const N: usize>(first: u16) -> [f32; N] {
    std::array::from_fn(|index| real(first + index as u16))
}
fn doubles(first: u16) -> [f64; 3] {
    std::array::from_fn(|index| -0.125 + 10.0 * f64::from(first + index as u16))
}

fn client_messages(contract: &Contract) -> Vec<(&'static str, ClientMessage)> {
    vec![
        (
            "STRUCT_REQ_JOIN_V2",
            ClientMessage::Join(Box::new(contract.join_request("Ann O'Nym", "witch"))),
        ),
        ("STRUCT_REQ_SKIN_CYCLE", ClientMessage::NextSkin),
        (
            "STRUCT_REQ_INPUT_MOVE",
            ClientMessage::Move(MoveInput {
                x: -1,
                y: -2,
                z: -3,
                flags: 4,
                yaw100: signed(5),
                seq: whole(6),
            }),
        ),
        (
            "STRUCT_REQ_ITEM_ACTION",
            ClientMessage::Item(ItemAction {
                kind: 1,
                item_id: whole(2),
                pos: reals(3),
            }),
        ),
        ("STRUCT_REQ_SNAPSHOT_ACK", ClientMessage::Ack(whole(1))),
        (
            "STRUCT_REQ_SWING",
            ClientMessage::Swing {
                target: whole(1),
                debug: false,
            },
        ),
        ("STRUCT_REQ_RESPAWN", ClientMessage::Respawn(reals(1))),
        (
            "STRUCT_REQ_LAG",
            ClientMessage::LagProbe(LagProbe {
                stamp: [1, 2, 3],
                trace_seq: long(4),
                client_send_us: long(5),
            }),
        ),
        (
            "STRUCT_REQ_TALK",
            ClientMessage::Talk(b"Hello there".into()),
        ),
    ]
}

fn server_messages(contract: &Contract) -> Vec<(&'static str, ServerMessage)> {
    let curvature = (contract.wire == WireLayout::Numabe).then(|| Curvature {
        present: true,
        kind: 4,
        kappa: real(5),
        anchor: reals(6),
    });
    let entity = |base: u16| {
        let small = |n: u16| (base + n) as u8;
        SnapshotEntity {
            id: whole(base + 1),
            entity_type: small(2),
            life: small(3),
            mount: small(4),
            locomotion: small(5),
            combat: small(6),
            presentation_kind: whole(base + 7),
            state_flags: small(8),
            pos: reals(base + 9),
            dir: real(base + 12),
            hp: signed(base as i16 + 13),
            max_hp: signed(base as i16 + 14),
            last_tick: long(base + 15),
            started_tick: long(base + 16),
            applied_input_seq: whole(base + 17),
            vel: reals(base + 18),
            yaw: real(base + 21),
            yaw_vel: real(base + 22),
            slope: real(base + 23),
            accum_contact: real(base + 24),
            knockback: reals(base + 25),
            terrain_z: real(base + 27),
            support_z: real(base + 28),
            support_item: whole(base + 29),
            support_source: small(30),
            support_valid: true,
            s3_pose: (contract.wire == WireLayout::Numabe && base == 0).then(|| S3Pose {
                ground: doubles(41),
                east: doubles(44),
            }),
        }
    };
    let collision_sample = |base: u16| CollisionSample {
        source: base as u8 + 1,
        flags: base as u8 + 2,
        item_id: whole(base + 3),
        entity_id: huge(base + 4),
        instance_id: huge(base + 5),
        mesh_id: huge(base + 6),
        face: long(base + 7),
        min: reals(base + 8),
        max: reals(base + 11),
        normal: reals(base + 14),
    };
    let appearance_entry = |base: u16| AppearanceEntry {
        slot: whole(base + 1),
        item: whole(base + 2),
        style: whole(base + 3),
        flags: whole(base + 4),
    };
    vec![
        (
            "STRUCT_RSP_JOIN",
            ServerMessage::Joined(Box::new(Joined {
                world_seed: long(3),
                curvature,
                ..contract.joined(1, whole(2))
            })),
        ),
        (
            "STRUCT_BRC_JOIN_REJECT_V2",
            ServerMessage::Refused {
                reason: 1,
                version: whole(2),
            },
        ),
        (
            "STRUCT_BRC_JOIN",
            ServerMessage::PlayerJoined(PlayerJoined {
                life: 1,
                mount: 2,
                locomotion: 3,
                combat: 4,
                pos: reals(5),
                dir: real(8),
                id: whole(9),
                presentation_kind: whole(10),
                started_tick: long(11),
                name: "Ann O'Nym".into(),
            }),
        ),
        ("STRUCT_BRC_EXIT", ServerMessage::PlayerLeft(whole(1))),
        (
            "STRUCT_BRC_APPEARANCE_STATE_V2",
            ServerMessage::Appearance(Appearance {
                entity_type: 1,
                entity_id: whole(2),
                revision: long(3),
                version: whole(4),
                profile: whole(5),
                skin: whole(6),
                mount: whole(7),
                variation: whole(8),
                rig: whole(9),
                source: 10,
                projection: 11,
                subject: 12,
                subject_key: "adventurer".into(),
                entries: [12, 16, 20].map(appearance_entry).into(),
            }),
        ),
        (
            "STRUCT_BRC_ITEM_CHANGE_V2",
            ServerMessage::ItemChange(ItemChange {
                kind: 1,
                item_id: whole(2),
                owner: whole(3),
                definition: whole(4),
                style: whole(5),
                equip_slot: whole(6),
                state_flags: whole(7),
                event_id: long(8),
                tick: long(9),
                pos: reals(10),
            }),
        ),
        (
            "STRUCT_BRC_DECAL_ADD",
            ServerMessage::Decal(Decal {
                material: 1,
                event_id: long(2),
                tick: long(3),
                x: real(4),
                y: real(5),
                radius: real(6),
            }),
        ),
        (
            "STRUCT_BRC_SWING",
            ServerMessage::Swing(Swing {
                attacker: whole(1),
                target: whole(2),
                weapon: whole(3),
                pos: reals(4),
                dir: real(7),
                target_pos: reals(8),
            }),
        ),
        (
            "STRUCT_BRC_DAMAGE",
            ServerMessage::Damage(Damage {
                amount: 1,
                target: whole(2),
                attacker: whole(3),
                new_hp: signed(4),
            }),
        ),
        (
            "STRUCT_BRC_DEATH",
            ServerMessage::Death {
                dead: whole(1),
                killer: whole(2),
            },
        ),
        (
            "STRUCT_BRC_RESPAWN",
            ServerMessage::Respawn {
                player: whole(1),
                pos: reals(2),
            },
        ),
        (
            "STRUCT_BRC_TALK",
            ServerMessage::Talk {
                player: 123,
                text: b"Hello there".into(),
            },
        ),
        (
            "STRUCT_RSP_LAG",
            ServerMessage::LagAnswer(LagAnswer {
                stamp: [1, 2, 3],
                trace_seq: long(4),
                client_send_us: long(5),
                server_rx_us: long(6),
                server_enqueue_us: long(7),
                server_flush_start_us: long(8),
                server_flush_finish_us: long(9),
                server_rx_epoch_us: huge(10),
                server_enqueue_epoch_us: huge(11),
                server_flush_start_epoch_us: huge(12),
                server_flush_finish_epoch_us: huge(13),
                previous_trace_seq: long(14),
                previous_flush_finish_us: long(15),
                previous_flush_finish_epoch_us: huge(16),
            }),
        ),
        (
            "STRUCT_BRC_COLLISION_DEBUG",
            ServerMessage::CollisionDebug(Box::new(CollisionDebug {
                total_count: whole(1),
                player: whole(2),
                tick: long(3),
                chunk_index: 4,
                chunk_count: 5,
                support_source: 6,
                push_source: 7,
                support_item: whole(8),
                player_pos: reals(9),
                support_z: real(12),
                samples: vec![collision_sample(12), collision_sample(28)],
            })),
        ),
        (
            "SNAPSHOT",
            ServerMessage::Snapshot(contract.snapshot(
                true,
                whole(1),
                long(2),
                vec![entity(0), entity(50)],
            )),
        ),
    ]
}

#[test]
fn messages_have_the_bytes_of_the_cpp_structs() {
    for (product, contract) in [("root", Contract::root()), ("numabe", Contract::numabe())] {
        let mut samples = samples(product);
        for (name, message) in client_messages(&contract) {
            let expected = samples.remove(name).unwrap();
            assert_eq!(message.encode(), expected, "{product} {name}");
            assert_eq!(
                ClientMessage::decode(&expected),
                Ok(message),
                "{product} {name}"
            );
        }
        for (name, message) in server_messages(&contract) {
            let expected = samples.remove(name).unwrap();
            assert_eq!(message.encode(), expected, "{product} {name}");
            assert_eq!(
                ServerMessage::decode(&expected),
                Ok(message),
                "{product} {name}"
            );
        }
        assert!(samples.is_empty(), "not compared: {:?}", samples.keys());
    }
}

/// The recorder names every field, so none can be missing from the samples.
#[test]
fn recorded_layouts_are_complete() {
    for (product, wire) in [("root", WireLayout::Root), ("numabe", WireLayout::Numabe)] {
        let layout = golden(&format!("{product}/layout.txt"));
        let mut sizes = BTreeMap::new();
        let mut current = String::new();
        let mut end = 0;
        for line in layout.lines() {
            let mut words = line.split_whitespace();
            let name = words.next().unwrap();
            let numbers: Vec<usize> = words.map(|word| word.parse().unwrap()).collect();
            if line.starts_with(' ') {
                assert_eq!(numbers[0], end, "{product} {current}.{name}");
                end += numbers[1];
            } else {
                assert_eq!(sizes.get(&current).copied().unwrap_or(0), end, "{current}");
                current = name.to_owned();
                sizes.insert(current.clone(), numbers[0]);
                end = 0;
            }
        }
        assert_eq!(sizes["STRUCT_RSP_JOIN"], wire.joined_size());
        let pose = sizes.get("STRUCT_SNAPSHOT_ENTITY_S3_POSE").unwrap_or(&0);
        assert_eq!(sizes["STRUCT_SNAPSHOT_ENTITY"] + pose, wire.entity_size());
        for (name, bytes) in samples(product) {
            if let Some(size) = sizes.get(&name) {
                assert_eq!(bytes.len(), *size, "{product} {name}");
            }
        }
    }
}

#[test]
fn input_is_quantised_as_in_cpp() {
    let bits = |word: &str| f32::from_bits(u32::from_str_radix(word, 16).unwrap());
    let mut compared = 0;
    for line in golden("root/input.txt").lines() {
        let words: Vec<&str> = line.split(' ').collect();
        match words[0] {
            "force" => {
                let expected: i8 = words[2].parse().unwrap();
                let input = MoveInput::new([bits(words[1]); 3], 0.0, 0, 1);
                assert_eq!([input.x, input.y, input.z], [expected; 3], "{line}");
            }
            "yaw" => {
                let expected: i16 = words[2].parse().unwrap();
                let input = MoveInput::new([0.0; 3], bits(words[1]), 0, 1);
                assert_eq!(input.yaw100, expected, "{line}");
            }
            "flags" => {
                let numbers: Vec<u8> = words[1..].iter().map(|n| n.parse().unwrap()).collect();
                let flags = numbers[0] * move_flags::JUMP
                    + numbers[1] * move_flags::FLY
                    + numbers[2] * move_flags::ATTACK
                    + (numbers[3] << move_flags::MOUNT_SHIFT);
                assert_eq!(flags, numbers[4], "{line}");
            }
            other => panic!("{other}"),
        }
        compared += 1;
    }
    assert!(compared > 6000);
}

#[test]
fn damaged_messages_are_refused() {
    for contract in [Contract::root(), Contract::numabe()] {
        for (name, message) in server_messages(&contract) {
            let bytes = message.encode();
            for size in 0..bytes.len() {
                // A shorter numabe answer to a join is a root answer.
                if !(name == "STRUCT_RSP_JOIN" && size == WireLayout::Root.joined_size()) {
                    assert!(
                        ServerMessage::decode(&bytes[..size]).is_err(),
                        "{name} {size}"
                    );
                }
            }
        }
        for (name, message) in client_messages(&contract) {
            let bytes = message.encode();
            for size in 0..bytes.len() {
                assert!(
                    ClientMessage::decode(&bytes[..size]).is_err(),
                    "{name} {size}"
                );
            }
        }
    }
    assert_eq!(
        ServerMessage::decode(b"?"),
        Err(DecodeError::UnknownToken(b'?'))
    );
}

#[test]
fn a_join_is_checked_in_the_order_of_the_cpp_server() {
    let contract = Contract::numabe();
    let good = contract.join_request("Ann", "");
    assert_eq!(contract.check(&good), Ok(()));
    let reason = |change: fn(&mut JoinRequest)| {
        let mut join = good.clone();
        change(&mut join);
        contract.check(&join).unwrap_err()
    };
    assert_eq!(
        reason(|join| join.version = 3),
        RefuseReason::ContractVersion
    );
    assert_eq!(
        reason(|join| join.bundle_hash.clear()),
        RefuseReason::BundleHash
    );
    assert_eq!(
        reason(|join| join.ids_lock_hash.clear()),
        RefuseReason::IdsLockHash
    );
    assert_eq!(
        reason(|join| join.lut_hash.clear()),
        RefuseReason::GlyphManifest
    );
    assert_eq!(
        reason(|join| {
            join.bundle_hash.clear();
            join.version = 9;
        }),
        RefuseReason::ContractVersion
    );
    assert_eq!(normalize_name(""), "player");
    assert_eq!(normalize_name(&"x".repeat(40)).len(), 31);
    assert!(name_is_valid("Ann O'Nym"));
    assert!(!name_is_valid("Zoë"));
}
