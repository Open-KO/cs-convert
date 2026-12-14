//! MAP-060 to MAP-062 skeletons and their timelines.

use crate::index::DataFile;

use cs_formats::character::{
    Channel, ChannelKeys, Joint, JointTransform, Skeleton, Timeline,
    skeleton::{MAX_JOINTS, mat4_inverse},
};
use cs_pack_core::{AssetKind, Role};
use ko_formats::{
    coordinates::{self, FRAMES_PER_SECOND},
    n3joint::{Keys, Layout, Skeleton as StockSkeleton, Track},
};
use serde_json::{Value, json};

use crate::{
    asset::{Asset, Target},
    index::ClientIndex,
    plugin::{ConversionContext, Converted, DeviationNote, Format, FormatResult, Parsed},
};

pub use ko_eval::joints as reference;

const IDENTITY_ROTATION: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

pub struct SkeletonFormat;

impl Format for SkeletonFormat {
    type Data = StockSkeleton;
    const KIND: &'static str = "n3joint";
    const EXTENSIONS: &'static [&'static str] = &["n3joint"];

    fn roots(&self, _index: &ClientIndex) -> Vec<String> {
        Vec::new()
    }

    fn read(&self, file: DataFile) -> FormatResult<Parsed<Self::Data>> {
        let data = StockSkeleton::read(file)?;
        let known_defects = if data.layout == Layout::Legacy {
            vec!["legacy skeleton has no orientation track and is unavailable on stock load".into()]
        } else {
            Vec::new()
        };
        Ok(Parsed {
            data,
            references: Vec::new(),
            known_defects,
        })
    }

    fn is_available(&self, data: &Self::Data) -> bool {
        data.layout == Layout::Current
    }

    fn convert(
        &self,
        source: &str,
        data: &Self::Data,
        _context: &ConversionContext<'_>,
    ) -> FormatResult<Converted> {
        if !self.is_available(data) {
            return Ok(Converted::default());
        }
        let (skeleton, timeline, deviations) = map_skeleton(data)?;
        Ok(Converted {
            assets: vec![
                Asset {
                    id: Target::Skeleton.asset_id(source)?,
                    kind: AssetKind::Skeleton,
                    role: Role::Client,
                    bytes: skeleton.to_glb()?,
                },
                Asset {
                    id: Target::Timeline.asset_id(source)?,
                    kind: AssetKind::Animation,
                    role: Role::Client,
                    bytes: timeline.to_glb()?,
                },
            ],
            deviations,
        })
    }

    fn inspect(&self, data: &Self::Data) -> FormatResult<Value> {
        let joints: Vec<_> = data
            .joints
            .iter()
            .map(|joint| {
                json!({
                    "name": joint.name,
                    "parent": joint.parent,
                    "position": joint.position,
                    "rotation": joint.rotation,
                    "scale": joint.scale,
                    "position_keys": inspect_track(&joint.position_keys),
                    "rotation_keys": inspect_track(&joint.rotation_keys),
                    "scale_keys": inspect_track(&joint.scale_keys),
                    "orientation_keys": inspect_track(&joint.orientation_keys),
                })
            })
            .collect();
        let layout = match data.layout {
            Layout::Current => "current",
            Layout::Legacy => "legacy",
        };
        Ok(json!({
            "kind": Self::KIND,
            "layout": layout,
            "joint_count": joints.len(),
            "joints": joints,
        }))
    }
}

fn inspect_track(track: &Track) -> Value {
    let count = track.count();
    match track {
        Track::Empty(_) => json!({"count": count}),
        Track::Vectors(keys) => json!({"count": count, "kind": 0, "rate": keys.rate, "keys": keys.values}),
        Track::Quaternions(keys) => {
            json!({"count": count, "kind": 1, "rate": keys.rate, "keys": keys.values})
        }
        Track::Unusable { kind, rate, .. } => {
            json!({"count": count, "kind": kind, "rate": rate, "usable": false})
        }
    }
}

/// Map a registry-resolved stock skeleton. Character descriptors can use
/// `Target::Skeleton` and `Target::Timeline` with the key from `ConversionContext::resolve`.
pub fn map_skeleton(data: &StockSkeleton) -> FormatResult<(Skeleton, Timeline, Vec<DeviationNote>)> {
    if data.layout == Layout::Legacy {
        return Err("legacy skeleton is unavailable on stock load".into());
    }
    if data.joints.is_empty() || data.joints.len() > MAX_JOINTS {
        return Err("skeleton joint count is outside the engine limit".into());
    }

    let bind = reference::bind_matrices(&reference_joints(data)).ok_or("invalid skeleton parent order")?;
    let mut joints = Vec::with_capacity(data.joints.len());
    let mut channels = Vec::new();
    let mut deviations = RotationDeviations::default();

    for (index, (joint, bind)) in data.joints.iter().zip(bind).enumerate() {
        let root = joint.parent.is_none();
        let rotation = identity_if_zero(joint.rotation);
        deviations.nonunit |= nonunit(rotation);
        let bind = coordinates::model_matrix(bind).as_flattened().try_into()?;
        let inverse_bind = mat4_inverse(&bind)
            .ok_or_else(|| format!("joint {index} has a singular or unrepresentable bind matrix"))?;
        joints.push(Joint {
            name: (!joint.name.is_empty()).then(|| joint.name.clone()),
            parent: joint.parent,
            rest: JointTransform {
                translation: coordinates::model_point(joint.position),
                rotation: coordinates::model_quaternion(rotation),
                scale: if root { joint.scale } else { [1.0; 3] },
            },
            scale_in_parent_space: root,
            inverse_bind,
        });

        let node = index.try_into()?;
        if let Some(keys) = joint.position_keys.vectors() {
            let values = keys
                .values
                .iter()
                .copied()
                .map(coordinates::model_point)
                .collect();
            channels.push(channel(node, keys.rate, ChannelKeys::Translation(values)));
        }
        if let Some(keys) = rotation_channel(
            node,
            joint.rotation,
            joint.rotation_keys.quaternions(),
            joint.orientation_keys.quaternions(),
            &mut deviations,
        )? {
            channels.push(keys);
        }
        if root && let Some(keys) = joint.scale_keys.vectors() {
            channels.push(channel(node, keys.rate, ChannelKeys::Scale(keys.values.clone())));
        }
    }

    // The engine requires a channel. A constant root translation preserves a static rest pose.
    if channels.is_empty() {
        channels.push(channel(
            0,
            FRAMES_PER_SECOND as f32,
            ChannelKeys::Translation(vec![joints[0].rest.translation]),
        ));
    }
    let skeleton = Skeleton::new(joints)?;
    let timeline = Timeline::for_skeleton(&skeleton, FRAMES_PER_SECOND as f32, channels)?;
    Ok((skeleton, timeline, deviations.notes()))
}

/// Borrow the parsed data in the evaluator's stock coordinate layout.
pub fn reference_joints(data: &StockSkeleton) -> Vec<reference::Joint<'_>> {
    fn view<const N: usize>(keys: &Keys<N>) -> reference::Keys<'_, N> {
        reference::Keys {
            rate: keys.rate,
            values: &keys.values,
        }
    }
    data.joints
        .iter()
        .map(|joint| reference::Joint {
            parent: joint.parent,
            position: joint.position,
            rotation: joint.rotation,
            scale: joint.scale,
            position_keys: joint.position_keys.vectors().map(view),
            rotation_keys: joint.rotation_keys.quaternions().map(view),
            scale_keys: joint.scale_keys.vectors().map(view),
            orientation_keys: joint.orientation_keys.quaternions().map(view),
        })
        .collect()
}

fn channel(node: u32, rate: f32, keys: ChannelKeys) -> Channel {
    Channel {
        node,
        times: (0..keys.len()).map(|index| index as f32 / rate).collect(),
        keys,
        keys_per_second: Some(rate),
    }
}

fn rotation_channel(
    node: u32,
    rest: [f32; 4],
    rotation: Option<&Keys<4>>,
    orientation: Option<&Keys<4>>,
    deviations: &mut RotationDeviations,
) -> FormatResult<Option<Channel>> {
    let Some(track) = rotation.or(orientation) else {
        return Ok(None);
    };
    if let (Some(rotation), Some(orientation)) = (rotation, orientation)
        && (rotation.rate != orientation.rate || rotation.values.len() != orientation.values.len())
    {
        return Err(format!("joint {node} rotation and orientation tracks have different grids").into());
    }
    deviations.orientation |= orientation.is_some();
    // The stock linear fallback can produce a nonunit sample from unit keys.
    deviations.nonunit |= rotation.is_some_and(|keys| {
        keys.values
            .array_windows()
            .any(|&[a, b]| a != [0.0; 4] && b != [0.0; 4] && nonunit(reference::slerp(a, b, 0.5)))
    });
    let mut previous = IDENTITY_ROTATION;
    let mut values = Vec::with_capacity(track.values.len());
    for index in 0..track.values.len() {
        let mut q = rotation.map_or(rest, |keys| keys.values[index]);
        if rotation.is_some() && q == [0.0; 4] {
            deviations.zero = true;
            q = previous;
        }
        q = identity_if_zero(q);
        deviations.nonunit |= nonunit(q);
        previous = q;
        if let Some(orientation) = orientation {
            let o = identity_if_zero(orientation.values[index]);
            deviations.nonunit |= nonunit(o);
            q = compose(o, q);
        }
        values.push(coordinates::model_quaternion(q));
    }
    Ok(Some(channel(node, track.rate, ChannelKeys::Rotation(values))))
}

fn identity_if_zero(rotation: [f32; 4]) -> [f32; 4] {
    if rotation == [0.0; 4] {
        IDENTITY_ROTATION
    } else {
        rotation
    }
}

fn nonunit(rotation: [f32; 4]) -> bool {
    // Allow the round-off of a unit quaternion stored in f32.
    let squared_length: f64 = rotation.into_iter().map(|v| f64::from(v).powi(2)).sum();
    (squared_length - 1.0).abs() > f64::from(f32::EPSILON) * 4.0
}

fn compose([x, y, z, w]: [f32; 4], [i, j, k, r]: [f32; 4]) -> [f32; 4] {
    [
        w * i + x * r + y * k - z * j,
        w * j - x * k + y * r + z * i,
        w * k + x * j - y * i + z * r,
        w * r - x * i - y * j - z * k,
    ]
}

#[derive(Default)]
struct RotationDeviations {
    zero: bool,
    orientation: bool,
    nonunit: bool,
}

impl RotationDeviations {
    fn notes(self) -> Vec<DeviationNote> {
        [
            (
                self.zero,
                "MAP-090",
                "replaced zero rotation keys by the previous rotation",
            ),
            (
                self.orientation,
                "MAP-091",
                "composed orientation and rotation before interpolating",
            ),
            (
                self.nonunit,
                "MAP-092",
                "engine normalizes nonunit quaternions during posing",
            ),
        ]
        .into_iter()
        .filter(|(affected, _, _)| *affected)
        .map(|(_, requirement, reason)| DeviationNote {
            requirement: requirement.into(),
            reason: reason.into(),
        })
        .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use cs_formats::character::{ChannelKeys, Skeleton, Timeline, timeline};

    use super::SkeletonFormat;
    use crate::{
        plugin::Converted,
        test_support::{
            Client, Parsed,
            n3::{empty, joint, track},
        },
    };

    const UNIT: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
    const ONE: [f32; 3] = [1.0; 3];

    fn convert(bytes: Vec<u8>) -> (Skeleton, Timeline, Converted) {
        let client = Client::new();
        client.file("demo/rig.n3joint", bytes);
        let index = client.index();
        let mut parsed = Parsed::default();
        parsed.read(&index, &SkeletonFormat, "demo/rig.n3joint");
        let (converted, _) = parsed
            .convert(&index, &SkeletonFormat, "demo/rig.n3joint", &BTreeMap::new())
            .unwrap();
        let asset = |id: &str| {
            let asset = converted
                .assets
                .iter()
                .find(|asset| asset.id.as_str() == id)
                .unwrap();
            asset.bytes.clone()
        };
        let skeleton = Skeleton::from_slice(&asset("demo/rig.skel.glb")).unwrap();
        let timeline = Timeline::from_slice(&asset("demo/rig.timeline.glb")).unwrap();
        (skeleton, timeline, converted)
    }

    /// MAP-060: joints in file (pre-order) order with their rest translation and rotation (all-zero → identity), the
    /// root's rest scale with `scale_in_parent_space`, every other joint scale 1. MAP-061: inverse binds from the
    /// stock bind rule (frame-0 samples, scale on every joint). MAP-062: one channel per non-empty track with
    /// `keys_per_second` and key times k / rate; non-root scale keys dropped.
    #[test]
    fn map_060_061_062_skeleton_rest_bind_and_timeline() {
        let s = std::f32::consts::FRAC_1_SQRT_2;
        let scale = track(30.0, &[[2.0, 3.0, 4.0], [3.0, 4.0, 5.0], [4.0, 5.0, 6.0]]);
        let mut bytes = Vec::new();
        joint(
            &mut bytes,
            b"root",
            [[9.0; 3], [1.5; 3]],
            UNIT,
            [
                track(15.0, &[[0.0, 1.0, 3.0], [6.0, 1.0, 5.0]]),
                track(15.0, &[UNIT, [0.0, s, 0.0, s]]),
                scale.clone(),
                empty(),
            ],
            2,
        );
        joint(
            &mut bytes,
            b"branch",
            [[0.0, 3.0, 0.0], ONE],
            UNIT,
            [empty(), empty(), scale, empty()],
            1,
        );
        joint(
            &mut bytes,
            b"leaf",
            [[1.0, 0.0, 0.0], ONE],
            [0.0; 4],
            [empty(), empty(), empty(), empty()],
            0,
        );
        joint(
            &mut bytes,
            b"side",
            [[0.0; 3], [1.0, 2.0, 3.0]],
            [0.0, s, 0.0, s],
            [empty(), empty(), empty(), empty()],
            0,
        );
        let (skeleton, timeline, converted) = convert(bytes);
        assert!(converted.deviations.is_empty());

        let joints = skeleton.joints();
        assert_eq!(
            joints
                .iter()
                .map(|joint| (joint.name.as_deref(), joint.parent))
                .collect::<Vec<_>>(),
            [
                (Some("root"), None),
                (Some("branch"), Some(0)),
                (Some("leaf"), Some(1)),
                (Some("side"), Some(0))
            ]
        );
        // MAP-010's model-frame (X) mirror.
        assert_eq!(joints[0].rest.translation, [-9.0, 9.0, 9.0]);
        assert_eq!(joints[2].rest.translation, [-1.0, 0.0, 0.0]);
        assert_eq!(joints[2].rest.rotation, UNIT);
        assert_eq!(joints[3].rest.rotation, [0.0, -s, 0.0, s]);
        assert_eq!(
            (joints[0].rest.scale, joints[0].scale_in_parent_space),
            ([1.5; 3], true)
        );
        for joint in &joints[1..] {
            assert_eq!((joint.rest.scale, joint.scale_in_parent_space), (ONE, false));
        }
        // The bind applies the frame-0 scale keys of the root and the branch, (2, 3, 4) twice, to the leaf.
        assert_eq!(joints[2].inverse_bind[0], 0.25);
        assert_eq!(joints[2].inverse_bind[5], 1.0 / 9.0);
        assert_eq!(joints[2].inverse_bind[10], 1.0 / 16.0);

        let channels = timeline.channels();
        assert_eq!(channels.len(), 3);
        for (channel, rate, count) in [
            (&channels[0], 15.0, 2),
            (&channels[1], 15.0, 2),
            (&channels[2], 30.0, 3),
        ] {
            assert_eq!(channel.node, 0);
            assert_eq!(channel.keys_per_second, Some(rate));
            assert_eq!(
                channel.times,
                (0..count).map(|k| k as f32 / rate).collect::<Vec<_>>()
            );
        }
        assert!(matches!(&channels[0].keys, ChannelKeys::Translation(keys) if keys[1] == [-6.0, 1.0, 5.0]));
        assert!(matches!(&channels[1].keys, ChannelKeys::Rotation(keys) if keys[1] == [0.0, -s, 0.0, s]));
        assert!(matches!(&channels[2].keys, ChannelKeys::Scale(keys) if keys[2] == [4.0, 5.0, 6.0]));
    }

    /// MAP-090: an all-zero rotation key becomes the previous key. MAP-091: each rotation key is composed with the
    /// orientation key of the same index (orientation after rotation) into one channel. MAP-092: a nonunit
    /// quaternion is written as stored for the engine to normalise. Each is reported.
    #[test]
    fn map_090_091_092_rotation_key_deviations() {
        let s = std::f32::consts::FRAC_1_SQRT_2;
        let mut bytes = Vec::new();
        joint(
            &mut bytes,
            b"root",
            [[0.0; 3], ONE],
            [0.0, 0.0, 0.5, 1.0],
            [
                empty(),
                track(15.0, &[[s, 0.0, 0.0, s], [0.0; 4]]),
                empty(),
                track(15.0, &[[0.0, s, 0.0, s], UNIT]),
            ],
            0,
        );
        let (skeleton, timeline, converted) = convert(bytes);
        assert_eq!(
            converted
                .deviations
                .iter()
                .map(|note| note.requirement.as_str())
                .collect::<Vec<_>>(),
            ["MAP-090", "MAP-091", "MAP-092"]
        );
        assert_eq!(skeleton.joints()[0].rest.rotation, [0.0, 0.0, -0.5, 1.0]);
        let [channel] = timeline.channels() else {
            panic!("one channel")
        };
        let ChannelKeys::Rotation(keys) = &channel.keys else {
            panic!("rotation")
        };
        // Key 0: (0, s, 0, s) ∘ (s, 0, 0, s) = (½, ½, −½, ½), mirrored. Key 1: the zero key held at (s, 0, 0, s),
        // composed with the identity orientation.
        let close = |a: [f32; 4], b: [f32; 4]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6);
        assert!(close(keys[0], [0.5, -0.5, 0.5, 0.5]), "{:?}", keys[0]);
        assert!(close(keys[1], [s, 0.0, 0.0, s]), "{:?}", keys[1]);
        assert!(close(
            timeline::sample(&timeline, 0, 0.0).rotation.unwrap(),
            [0.5, -0.5, 0.5, 0.5]
        ));
    }
}
