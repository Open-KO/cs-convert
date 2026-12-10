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
