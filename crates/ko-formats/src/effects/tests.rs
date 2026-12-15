use super::*;

const BUNDLE: &[u8] = include_bytes!("../../fuzz/seed_corpus/fxb_read/v3-parts.fxb");
const PLUG: &[u8] = include_bytes!("../../fuzz/seed_corpus/n3fxplug_read/named.n3fxplug");

#[test]
fn t_conv_02_bundle_slot_layouts_and_versions() {
    let fixtures: [(i32, usize, bool, &[u8]); 4] = [
        (
            0,
            8,
            false,
            include_bytes!("../../fuzz/seed_corpus/fxb_read/v0-empty.fxb"),
        ),
        (
            1,
            16,
            false,
            include_bytes!("../../fuzz/seed_corpus/fxb_read/v1-short.fxb"),
        ),
        (
            2,
            16,
            false,
            include_bytes!("../../fuzz/seed_corpus/fxb_read/v2-short.fxb"),
        ),
        (
            2,
            26,
            true,
            include_bytes!("../../fuzz/seed_corpus/fxb_read/v2-full.fxb"),
        ),
    ];
    for (version, slots, static_flag, bytes) in fixtures {
        let bundle = FxBundle::from_slice(bytes).unwrap();
        assert_eq!(bundle.version, version);
        assert_eq!(bundle.slots.len(), slots);
        assert_eq!(bundle.consumed_bytes, bytes.len());
        assert_eq!(bundle.trailing_bytes, 0);
        assert_eq!(bundle.static_flag, static_flag);
        assert!(!bundle.quake_flag);
    }

    let old = FxBundle::from_slice(fixtures[1].3).unwrap();
    let part = old.parts().next().unwrap();
    assert!(!part.common.alpha_blend);
    assert_eq!(part.common.render_flags, 0xc7);
    let PartData::Particle(particle) = &part.data else {
        panic!("expected the legacy particle");
    };
    assert_eq!(particle.size_min, particle.size_max);
    assert_eq!(particle.emission, Emission::Spread { angle: 27.0 });
    assert!(particle.colour_keys.is_none());
    assert!(particle.emitter_shape.is_none());
}

#[test]
fn t_conv_02_bundle_parts_references_and_tail() {
    let bundle = FxBundle::from_slice(BUNDLE).unwrap();
    assert_eq!(bundle.slots.len(), 26);
    assert_eq!(bundle.slots[0], FxSlot::Unknown(-12));
    assert_eq!(bundle.trailing_bytes, b"synthetic tail".len());
    assert_eq!(bundle.life, 12.0);
    assert_eq!(bundle.loaded_life(), 10.0);
    assert!(bundle.depends_on_target_size && bundle.static_flag && bundle.quake_flag);
    assert_eq!(bundle.quake_delay, 0.75);
    let parts: Vec<_> = bundle.parts().collect();
    let [
        PartData::Particle(particle),
        PartData::Billboard(billboard),
        PartData::Mesh(mesh),
        PartData::GroundBoard(ground),
    ] = parts.iter().map(|part| &part.data).collect::<Vec<_>>()[..]
    else {
        panic!("expected all four types in order");
    };
    assert_eq!(parts[0].common.blink.as_ref().unwrap().show_time, 4.0);
    assert_eq!(parts[0].common.life, 15.0);
    assert_eq!(parts[0].common.loaded_life(), 10.0);
    assert_eq!(
        parts[0].common.frame_reference(4).as_deref(),
        Some("Fx\\Frames\\P0004.dxt")
    );
    assert_eq!(parts[0].common.frame_reference(5), None);
    assert_eq!(
        parts[0].data.shape_reference(),
        Some("Fx\\Shapes\\Emitter.N3Shape")
    );
    assert_eq!(parts[2].data.shape_reference(), Some("Fx/Shapes/Mesh.N3Shape"));
    assert_eq!(
        particle.emission,
        Emission::Gather {
            point: [1.0, 2.0, 3.0]
        }
    );
    assert_eq!(
        particle.colour_keys.as_deref(),
        Some([0xffff_fffe, 0x8011_2233].as_slice())
    );
    assert!(particle.upright && particle.no_distance_thinning);
    assert!(billboard.turning && billboard.on_screen);
    assert_eq!(billboard.orientation.unwrap()[11], 11.0);
    assert_eq!(mesh.base_scale, Some([10.0, 11.0, 12.0]));
    assert!(mesh.blink_fade && mesh.loop_shape && mesh.face_camera);
    assert_eq!(ground.lift, 0.25);
    assert!(ground.on_objects);
}

#[test]
fn arch_121_effect_readers_refuse_truncation_and_malformed_fields() {
    let end = FxBundle::from_slice(BUNDLE).unwrap().consumed_bytes;
    for len in 0..end {
        assert!(
            FxBundle::from_slice(&BUNDLE[..len]).is_err(),
            "bundle prefix {len}"
        );
    }
    for len in 0..PLUG.len() {
        assert!(FxPlug::from_slice(&PLUG[..len]).is_err(), "plug prefix {len}");
    }
    let mut bundle = BUNDLE.to_vec();
    // Header, an unknown slot, a slot type and its start time precede this byte.
    bundle[13 + 4 + 4 + 4] = 255;
    assert!(FxBundle::from_slice(&bundle).is_err());

    let mut plug = PLUG.to_vec();
    plug.push(0);
    assert!(FxPlug::from_slice(&plug).is_err());
    plug.pop();
    let behaviour = plug.len() - 4;
    plug[behaviour..].copy_from_slice(&3i32.to_le_bytes());
    assert!(FxPlug::from_slice(&plug).is_err());
}

#[test]
fn t_conv_02_plug_names_transforms_and_behaviours() {
    let plug = FxPlug::from_slice(PLUG).unwrap();
    assert_eq!(plug.name, "fixture");
    assert_eq!(
        plug.entries
            .iter()
            .map(|entry| entry.behaviour)
            .collect::<Vec<_>>(),
        [
            PlugBehaviour::Always,
            PlugBehaviour::Moving,
            PlugBehaviour::Periodic
        ],
    );
    let entry = &plug.entries[0];
    assert_eq!(entry.name, "always");
    assert_eq!(entry.bundle, "Fx\\Sample.FXB");
    assert_eq!(entry.joint, 2);
    assert_eq!(entry.offset, [1.0, 2.0, 3.0]);
    assert_eq!(entry.direction, [0.0, 0.0, 1.0]);
    assert_eq!(entry.scale, 0.5);

    let oversized = FxPlug::from_slice(include_bytes!(
        "../../fuzz/seed_corpus/n3fxplug_read/oversized-name.n3fxplug"
    ))
    .unwrap();
    assert!(oversized.oversized_name);
    assert!(oversized.entries[0].oversized_name);
    assert_eq!(oversized.entries[0].bundle, entry.bundle);
}

/// 51e §1.11 (Q-1876): bundle versions 4 to 6 read their later fields after §1.2's, in order; version 5's
/// `long_life` keeps the bundle's life above ten seconds; version 7 fails with its reason.
#[test]
fn map_150_later_bundle_versions() {
    use fixture::SyntheticBundle;
    for version in 0..=6 {
        let mut synthetic = SyntheticBundle::new(version, 2, 7);
        synthetic.long_life = version >= 5;
        let bundle =
            FxBundle::from_slice(&synthetic.bytes()).unwrap_or_else(|error| panic!("{version}: {error}"));
        assert_eq!(bundle.version, version);
        assert_eq!(bundle.trailing_bytes, 0, "{version}");
        assert_eq!(bundle.long_life, version >= 5, "{version}");
        assert_eq!(
            bundle.loaded_life(),
            if version >= 5 { 12.0 } else { 10.0 },
            "{version}"
        );
        assert_eq!(bundle.is_later(), version > 3, "{version}");
        assert!(matches!(
            bundle.parts().next().unwrap().data,
            PartData::Billboard(_)
        ));
    }
    let error = FxBundle::from_slice(&SyntheticBundle::new(7, 2, 7).bytes()).unwrap_err();
    assert_eq!(error.to_string(), "unsupported effect bundle version");
}

/// 51e §1.11: the part versions above 1534's (common 4, particle 8 to 11, billboard 8 and 9, mesh 9, ground board 3)
/// read, each later field after the lower versions'; one more fails the bundle with its reason. A particle of version 9
/// carries its thinning range.
#[test]
fn map_150_later_part_versions() {
    use fixture::SyntheticBundle;
    for (kind, last) in [(1, 11), (2, 9), (3, 9), (4, 3)] {
        for version in [last - 1, last] {
            let bundle = FxBundle::from_slice(&SyntheticBundle::new(3, kind, version).bytes())
                .unwrap_or_else(|error| panic!("type {kind} version {version}: {error}"));
            let part = bundle.parts().next().unwrap();
            assert_eq!(part.type_version, version);
            let later = match kind {
                1 => version > 7,
                2 => version > 7,
                3 => version > 8,
                _ => version > 2,
            };
            assert_eq!(bundle.is_later(), later, "type {kind} version {version}");
        }
        let error = FxBundle::from_slice(&SyntheticBundle::new(3, kind, last + 1).bytes()).unwrap_err();
        assert_eq!(
            error.to_string(),
            "unsupported effect part type version",
            "type {kind}"
        );
    }
    let mut thinned = SyntheticBundle::new(6, 1, 9);
    thinned.thin = [5.0, 40.0];
    let bundle = FxBundle::from_slice(&thinned.bytes()).unwrap();
    let PartData::Particle(particle) = &bundle.parts().next().unwrap().data else {
        panic!("a particle");
    };
    assert_eq!((particle.thin_near, particle.thin_far), (5.0, 40.0));
    assert_eq!(
        (particle.particle_life_min, particle.particle_life_max),
        (1.0, 2.0)
    );

    let mut common = SyntheticBundle::new(4, 2, 7);
    common.common_version = 4;
    let bundle = FxBundle::from_slice(&common.bytes()).unwrap();
    assert_eq!(bundle.parts().next().unwrap().common.version, 4);
    common.common_version = 5;
    let error = FxBundle::from_slice(&common.bytes()).unwrap_err();
    assert_eq!(error.to_string(), "unsupported effect common part version");
}

/// 51e §1.11: every unsettled field is read and named when it holds anything but 0, the bundle's then each part's;
/// at 0 none is named.
#[test]
fn map_150_later_unsettled_fields_are_named() {
    use fixture::SyntheticBundle;
    let named = |kind, version, common_version| {
        let mut synthetic = SyntheticBundle::new(6, kind, version);
        synthetic.common_version = common_version;
        synthetic.unsettled = 7;
        let set = FxBundle::from_slice(&synthetic.bytes()).unwrap().unsettled();
        synthetic.unsettled = 0;
        assert!(
            FxBundle::from_slice(&synthetic.bytes())
                .unwrap()
                .unsettled()
                .is_empty()
        );
        set.iter()
            .map(|field| (field.part, field.field))
            .collect::<Vec<_>>()
    };
    let bundle = [(None, "later_4a"), (None, "later_4b"), (None, "later_6")];
    let with = |part: &[&'static str]| {
        bundle
            .iter()
            .copied()
            .chain(part.iter().map(|&field| (Some(0), field)))
            .collect::<Vec<_>>()
    };
    assert_eq!(named(1, 10, 4), with(&["texture_2", "later_8", "later_10"]));
    assert_eq!(named(2, 8, 2), with(&["later_8"]));
    assert_eq!(named(3, 9, 2), with(&["shape_2"]));
    assert_eq!(named(4, 3, 2), with(&["later_3"]));
}

/// 51e §1.11 (Q-1879): bytes after the last field of a bundle of version 4 or above are reported, with their count and
/// whether any is not 0, and the bundle still reads, its fields as without them. A bundle of version 3 or below keeps
/// §1.10's reading, later parts or not: the bytes it never reads are counted and not reported.
#[test]
fn map_150_later_bundle_tail_is_reported() {
    use fixture::SyntheticBundle;
    let with_tail = |version, type_version, tail: &[u8]| {
        let mut synthetic = SyntheticBundle::new(version, 2, type_version);
        synthetic.long_life = true;
        synthetic.tail = tail.to_vec();
        FxBundle::from_slice(&synthetic.bytes()).unwrap_or_else(|error| panic!("{version} {tail:?}: {error}"))
    };
    let plain = with_tail(6, 8, &[]);
    assert_eq!(plain.later_tail(), None);
    let tails: [&[u8]; 5] = [&[0], &[0; 3], &[0; 4], &[0, 2, 9], &[7; 3241]];
    for tail in tails {
        let non_zero = tail.iter().any(|&byte| byte != 0);
        for version in 4..=6 {
            let bundle = with_tail(version, 8, tail);
            assert_eq!(
                bundle.later_tail(),
                Some(LaterTail {
                    bytes: tail.len(),
                    non_zero
                }),
                "{version} {tail:?}"
            );
            assert_eq!(bundle.consumed_bytes, with_tail(version, 8, &[]).consumed_bytes);
        }
        let bundle = with_tail(6, 8, tail);
        assert_eq!(
            (bundle.trailing_bytes, bundle.trailing_non_zero),
            (tail.len(), non_zero)
        );
        assert!(bundle.long_life && bundle.later_6 == 0);
        assert_eq!(bundle.slots, plain.slots);
    }
    // §1.10: a version-3 bundle, with a part of a later version or not.
    for type_version in [7, 8] {
        let bundle = with_tail(3, type_version, &[1, 2, 3, 4, 5]);
        assert_eq!(bundle.trailing_bytes, 5);
        assert_eq!(bundle.later_tail(), None, "type version {type_version}");
    }
}

/// 51e §1.11 (Q-1879): a part's second texture (common version 4) and a mesh's second shape (type version 9) are drawn
/// as absent and named when set; the other unsettled fields are drawn as 0.
#[test]
fn map_150_second_names_drawn_absent() {
    use fixture::SyntheticBundle;
    let drawn = |kind, version| {
        let mut synthetic = SyntheticBundle::new(6, kind, version);
        synthetic.common_version = 4;
        synthetic.unsettled = 7;
        FxBundle::from_slice(&synthetic.bytes())
            .unwrap()
            .unsettled()
            .into_iter()
            .map(|field| (field.part, field.field, field.drawn))
            .collect::<Vec<_>>()
    };
    let bundle = [
        (None, "later_4a", Drawn::AsZero),
        (None, "later_4b", Drawn::AsZero),
        (None, "later_6", Drawn::AsZero),
    ];
    let with = |part: &[(&'static str, Drawn)]| {
        bundle
            .iter()
            .copied()
            .chain(part.iter().map(|&(field, drawn)| (Some(0), field, drawn)))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        drawn(3, 9),
        with(&[("texture_2", Drawn::Absent), ("shape_2", Drawn::Absent)])
    );
    assert_eq!(
        drawn(1, 10),
        with(&[
            ("texture_2", Drawn::Absent),
            ("later_8", Drawn::AsZero),
            ("later_10", Drawn::AsZero)
        ])
    );
    assert_eq!(
        drawn(4, 3),
        with(&[("texture_2", Drawn::Absent), ("later_3", Drawn::AsZero)])
    );
}

/// 51e §1.11 (Q-1895): particle type 11 and billboard type 9 are type 10 and type 8 followed by three `u32`
/// (`later_grid`), kept as stored. The part reads as its type 10 or type 8 does; a grid other than 1, 1, 1 is listed
/// with its part and values, 1, 1, 1 is not, and the lower versions hold 1, 1, 1. A bundle that ends inside the 12
/// bytes fails.
#[test]
fn map_150_later_grid_read_and_kept() {
    use fixture::SyntheticBundle;
    let synthetic_in = |bundle, kind, version, grid| {
        let mut synthetic = SyntheticBundle::new(bundle, kind, version);
        synthetic.common_version = 4;
        synthetic.unsettled = 7;
        synthetic.grid = grid;
        synthetic.bytes()
    };
    let synthetic = |kind, version, grid| synthetic_in(6, kind, version, grid);
    let grid_of = |data: &PartData| match data {
        PartData::Particle(particle) => particle.later_grid,
        PartData::Billboard(billboard) => billboard.later_grid,
        _ => panic!("a particle or a billboard"),
    };
    let without_grid = |data: PartData| match data {
        PartData::Particle(particle) => PartData::Particle(Particle {
            later_grid: PLAIN_GRID,
            ..particle
        }),
        PartData::Billboard(billboard) => PartData::Billboard(Billboard {
            later_grid: PLAIN_GRID,
            ..billboard
        }),
        other => other,
    };
    for (kind, base, version) in [(1, 10, 11), (2, 8, 9)] {
        let base_bytes = synthetic(kind, base, [9, 9, 9]);
        let base_bundle = FxBundle::from_slice(&base_bytes).unwrap();
        let base_part = base_bundle.parts().next().unwrap();
        assert_eq!(
            base_part.data.later_grid(),
            Some(PLAIN_GRID),
            "type {kind} version {base}"
        );
        assert!(base_bundle.later_grids().is_empty());
        for grid in [[1, 1, 1], [4, 4, 15], [8, 8, 20], [0, 0, 0]] {
            let bytes = synthetic(kind, version, grid);
            let bundle = FxBundle::from_slice(&bytes)
                .unwrap_or_else(|error| panic!("type {kind} version {version}: {error}"));
            assert_eq!(bundle.consumed_bytes, bytes.len());
            assert_eq!(bundle.trailing_bytes, 0);
            assert_eq!(bundle.consumed_bytes, base_bundle.consumed_bytes + 12);
            assert!(bundle.is_later());
            let FxSlot::Part(part) = bundle.slots.into_iter().next().unwrap() else {
                panic!("a part in slot 0");
            };
            let part = *part;
            assert_eq!(part.type_version, version);
            assert_eq!(grid_of(&part.data), grid, "type {kind} version {version}");
            let bundle = FxBundle::from_slice(&bytes).unwrap();
            assert_eq!(
                bundle.later_grids(),
                if grid == PLAIN_GRID {
                    vec![]
                } else {
                    vec![LaterGrid { part: 0, grid }]
                },
                "type {kind} {grid:?}"
            );
            // The grid is no unsettled field drawn as 0: the list is the type 10 or type 8 part's.
            assert_eq!(bundle.unsettled(), base_bundle.unsettled());
            assert_eq!(part.common, base_part.common);
            assert_eq!(
                without_grid(part.data),
                without_grid(base_bundle_part(&base_bytes))
            );
        }
        // The 12 bytes follow the type 10 or type 8 layout, before the 25 empty slots and the bundle's trailer (13
        // bytes at version 6, 1 at version 2). A bundle that ends inside them fails, also at version 2, whose slot
        // table may end at the end of the file.
        for (bundle, trailer) in [(6, 13), (2, 1)] {
            let bytes = synthetic_in(bundle, kind, version, [4, 4, 15]);
            let base_bytes = synthetic_in(bundle, kind, base, [4, 4, 15]);
            let at = base_bytes.len() - 25 * 4 - trailer;
            assert_eq!(&bytes[at..at + 12], [4, 0, 0, 0, 4, 0, 0, 0, 15, 0, 0, 0]);
            assert_eq!(bytes[at + 12..], base_bytes[at..]);
            assert!(FxBundle::from_slice(&bytes).is_ok());
            for end in at..at + 12 {
                assert!(
                    FxBundle::from_slice(&bytes[..end]).is_err(),
                    "type {kind} in version {bundle}: ends {} bytes into the grid",
                    end - at
                );
            }
        }
    }
}

fn base_bundle_part(bytes: &[u8]) -> PartData {
    let FxSlot::Part(part) = FxBundle::from_slice(bytes)
        .unwrap()
        .slots
        .into_iter()
        .next()
        .unwrap()
    else {
        panic!("a part in slot 0");
    };
    part.data
}
