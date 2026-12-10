use cs_formats::character::{JointTransform, Skeleton, Timeline, skeleton::mat4_inverse, timeline};
use ko_eval::{
    joints::{Joint, Pose, bind_matrices},
    skinning::Matrix,
};
use ko_formats::{
    coordinates::{self, FRAMES_PER_SECOND},
    n3joint::{Keys, Skeleton as StockSkeleton},
};

use crate::skeleton::{map_skeleton, reference_joints};

use super::{Check, Counts};

pub(super) const UNEXPLAINED: &str = "unexplained joint matrix mismatches";
pub(super) const TOLERANCE: f32 = 1e-4;

pub fn compare_joint_matrices(
    stock: &StockSkeleton,
    skeleton: &Skeleton,
    timeline: &Timeline,
    mut frames: Vec<f32>,
    counts: &mut Counts,
) -> Check {
    let joints = reference_joints(stock);
    let mut reference = Reference::new(stock, &joints)?;
    if skeleton.len() != stock.joints.len() {
        return Err("MAP-102 joint count");
    }
    reference.check_timeline(timeline)?;
    frames.sort_by(f32::total_cmp);
    let mut passed = true;
    for frame in frames {
        let expected = reference.sample(frame)?;
        let pose = timeline::sample_pose(timeline, skeleton, frame);
        let actual = skeleton.pose_matrices(&pose);
        passed &= expected.compare_joints(actual, counts);
    }
    if passed {
        Ok(())
    } else {
        Err("MAP-102 animated joint matrices differ")
    }
}

/// MAP-236's height and radius tolerance, in metres.
pub(super) const BOX_TOLERANCE: f32 = 1e-3;

/// The stock character box (51b §2): the box around the joints' bind translations, an axis thinner than 0.5
/// widened by 0.25 on each side. Returns the unscaled height (the box's top) and the radius (half the
/// diagonal). The mirror of MAP-010 keeps y and the diagonal.
pub(crate) fn stock_box(stock: &StockSkeleton) -> Option<(f32, f32)> {
    let bind = bind_matrices(&reference_joints(stock))?;
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for matrix in &bind {
        for axis in 0..3 {
            min[axis] = min[axis].min(matrix[3][axis]);
            max[axis] = max[axis].max(matrix[3][axis]);
        }
    }
    if bind.is_empty() {
        return None;
    }
    for axis in 0..3 {
        if max[axis] - min[axis] < 0.5 {
            min[axis] -= 0.25;
            max[axis] += 0.25;
        }
    }
    let diagonal = (0..3)
        .map(|axis| (max[axis] - min[axis]).powi(2))
        .sum::<f32>()
        .sqrt();
    Some((max[1], diagonal / 2.0))
}

/// MAP-236: the CS height and radius (CHR-004) equal the stock box's within 0.001 m.
pub(super) fn check_box(stock: &StockSkeleton, skeleton: &Skeleton) -> Check {
    let (height, radius) = stock_box(stock).ok_or("MAP-236 invalid stock binds")?;
    if (skeleton.height(1.0) - height).abs() <= BOX_TOLERANCE
        && (skeleton.radius() - radius).abs() <= BOX_TOLERANCE
    {
        Ok(())
    } else {
        Err("MAP-236 character height or radius differs")
    }
}

pub(super) fn check_bind(stock: &StockSkeleton, skeleton: &Skeleton) -> Check {
    let bind = bind_matrices(&reference_joints(stock)).ok_or("MAP-102 invalid stock binds")?;
    if skeleton.len() != stock.joints.len() {
        return Err("MAP-102 joint count");
    }
    for ((actual, stock), expected) in skeleton.joints().iter().zip(&stock.joints).zip(bind) {
        if actual.parent != stock.parent || actual.name.as_deref().unwrap_or_default() != stock.name {
            return Err("MAP-102 joint hierarchy or order");
        }
        let actual_bind = mat4_inverse(&actual.inverse_bind).ok_or("MAP-102 inverse bind singular")?;
        if !matrices_match(&actual_bind, expected) {
            return Err("MAP-102 bind matrices differ");
        }
    }
    Ok(())
}

pub(super) struct Reference<'a> {
    stock: &'a StockSkeleton,
    pose: Pose<'a>,
    terminals: std::iter::Peekable<std::vec::IntoIter<f32>>,
    mapped: (Skeleton, Timeline),
    local_deviations: Vec<bool>,
}

impl<'a> Reference<'a> {
    pub(super) fn new(stock: &'a StockSkeleton, joints: &'a [Joint<'a>]) -> Result<Self, &'static str> {
        // Visit each track's terminal key before an overrun so the stock
        // reference has the value it retains when a track stops sampling.
        let mut terminals: Vec<_> = stock
            .joints
            .iter()
            .flat_map(|joint| {
                [
                    joint.position_keys.vectors().and_then(last_frame),
                    joint.rotation_keys.quaternions().and_then(last_frame),
                    joint.scale_keys.vectors().and_then(last_frame),
                    joint.orientation_keys.quaternions().and_then(last_frame),
                ]
            })
            .flatten()
            .collect();
        terminals.sort_by(f32::total_cmp);
        terminals.dedup();
        let (skeleton, timeline, _) =
            map_skeleton(stock).map_err(|_| "MAP-102 cannot model rotation deviations")?;
        let local_deviations = stock
            .joints
            .iter()
            .map(|joint| {
                joint.orientation_keys.quaternions().is_some()
                    || joint
                        .rotation_keys
                        .quaternions()
                        .is_some_and(|keys| keys.values.contains(&[0.0; 4]))
            })
            .collect();
        Ok(Self {
            stock,
            pose: Pose::new(joints),
            terminals: terminals.into_iter().peekable(),
            mapped: (skeleton, timeline),
            local_deviations,
        })
    }

    pub(super) fn check_timeline(&self, timeline: &Timeline) -> Check {
        if timeline.length_frames() != self.mapped.1.length_frames()
            || timeline.frame_rate() != self.mapped.1.frame_rate()
        {
            return Err("MAP-102 timeline extent or frame rate differs");
        }
        Ok(())
    }

    pub(super) fn sample(&mut self, frame: f32) -> Result<Frame, &'static str> {
        while self.terminals.peek().is_some_and(|terminal| *terminal < frame) {
            if let Some(terminal) = self.terminals.next() {
                self.pose.sample(terminal);
            }
        }
        self.pose.sample(frame);
        let (skeleton, animation) = &self.mapped;
        let mapped = timeline::sample_pose(animation, skeleton, frame);
        let mut affected = Vec::with_capacity(mapped.len());
        let mut corrected = Vec::with_capacity(mapped.len());
        for (((joint, stock), mapped), &deviation) in self
            .stock
            .joints
            .iter()
            .zip(self.pose.local())
            .zip(mapped)
            .zip(&self.local_deviations)
        {
            let local = deviation || (stock.rotation != [0.0; 4] && nonunit(&stock.rotation));
            affected.push(
                local
                    || joint
                        .parent
                        .and_then(|parent| affected.get(parent))
                        .copied()
                        .unwrap_or(false),
            );
            corrected.push(JointTransform {
                // The control pose borrows only the mapped rotations. Its
                // translation and scale still come from the stock evaluator.
                rotation: if local {
                    mapped.rotation
                } else {
                    coordinates::model_quaternion(stock.rotation)
                },
                translation: coordinates::model_point(stock.position),
                scale: if joint.parent.is_none() {
                    stock.scale
                } else {
                    [1.0; 3]
                },
            });
        }
        let corrected_joints = skeleton.pose_matrices(&corrected);
        Ok(Frame {
            stock: self.pose.matrices().ok_or("MAP-102 invalid stock pose")?,
            corrected_skin: skeleton.skin_matrices(&corrected_joints),
            corrected_joints,
            affected,
        })
    }
}

pub(super) struct Frame {
    pub(super) stock: Vec<Matrix>,
    pub(super) corrected_skin: Vec<[f32; 16]>,
    corrected_joints: Vec<[f32; 16]>,
    pub(super) affected: Vec<bool>,
}

impl Frame {
    pub(super) fn compare_joints(
        &self,
        actual: impl IntoIterator<Item = [f32; 16]>,
        counts: &mut Counts,
    ) -> bool {
        let mut passed = true;
        for (i, ((actual, stock), control)) in actual
            .into_iter()
            .zip(&self.stock)
            .zip(&self.corrected_joints)
            .enumerate()
        {
            let category = if matrices_match(&actual, *stock) {
                "animated joint matrices within tolerance"
            } else if self.affected[i] && array_matches(&actual, control) {
                "animated joint matrices explained by MAP-090 to MAP-092"
            } else {
                passed = false;
                UNEXPLAINED
            };
            *counts.entry(category).or_default() += 1;
        }
        passed
    }
}

fn last_frame<const N: usize>(keys: &Keys<N>) -> Option<f32> {
    Some(keys.values.len().checked_sub(1)? as f32 * FRAMES_PER_SECOND as f32 / keys.rate)
}

pub fn matrices_match(actual: &[f32; 16], stock: Matrix) -> bool {
    array_matches(actual, coordinates::model_matrix(stock).as_flattened())
}

fn array_matches(actual: &[f32], expected: &[f32]) -> bool {
    actual
        .iter()
        .zip(expected)
        .all(|(a, b)| (a - b).abs() <= TOLERANCE)
}

fn nonunit(q: &[f32; 4]) -> bool {
    let len: f64 = q.iter().map(|&v| f64::from(v).powi(2)).sum();
    (len - 1.0).abs() > f64::from(f32::EPSILON) * 4.0
}

#[cfg(test)]
mod box_tests {
    use ko_formats::n3joint::{Joint as StockJoint, Layout, Skeleton as StockSkeleton, Track};

    use super::{check_box, stock_box};
    use crate::skeleton::map_skeleton;

    fn joint(name: &str, parent: Option<usize>, position: [f32; 3]) -> StockJoint {
        StockJoint {
            name: name.into(),
            parent,
            position,
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0; 3],
            position_keys: Track::Empty(0),
            rotation_keys: Track::Empty(0),
            scale_keys: Track::Empty(0),
            orientation_keys: Track::Empty(0),
        }
    }

    #[test]
    fn map_236_box_matches_chr_004() {
        let stock = StockSkeleton {
            layout: Layout::Current,
            joints: vec![
                joint("root", None, [0.0, 0.0, 0.0]),
                joint("spine", Some(0), [0.1, 1.0, 0.0]),
                joint("head", Some(1), [0.0, 0.8, 0.0]),
            ],
        };
        let (height, radius) = stock_box(&stock).unwrap();
        assert!((height - 1.8).abs() < 1e-6);
        // x [0, 0.1] and z [0, 0] are widened by 0.25 on each side; y [0, 1.8] is not.
        let expected = ((0.6_f32).powi(2) + 1.8_f32.powi(2) + 0.5_f32.powi(2)).sqrt() / 2.0;
        assert!((radius - expected).abs() < 1e-6);
        let (skeleton, ..) = map_skeleton(&stock).unwrap();
        check_box(&stock, &skeleton).unwrap();
    }
}

#[cfg(test)]
mod map_102_tests {
    use ko_formats::n3joint::Skeleton as StockSkeleton;

    use super::{check_bind, compare_joint_matrices};
    use crate::{
        skeleton::map_skeleton,
        test_support::n3::{empty, joint, track},
    };

    /// A stock joint file (51b §2): a root moving and turning over three keys at 30 keys/s and a child at
    /// `child` from it.
    fn stock(child: [f32; 3], end: [f32; 3]) -> StockSkeleton {
        let s = std::f32::consts::FRAC_1_SQRT_2;
        let mut bytes = Vec::new();
        joint(
            &mut bytes,
            b"root",
            [[1.0, 2.0, 3.0], [1.0; 3]],
            [0.0, 0.0, 0.0, 1.0],
            [
                track(30.0, &[[1.0, 2.0, 3.0], [2.0, 2.0, 3.0], end]),
                track(
                    30.0,
                    &[[0.0, 0.0, 0.0, 1.0], [0.0, s, 0.0, s], [0.0, 1.0, 0.0, 0.0]],
                ),
                empty(),
                empty(),
            ],
            1,
        );
        joint(
            &mut bytes,
            b"child",
            [child, [1.0; 3]],
            [0.0, 0.0, 0.0, 1.0],
            [empty(), empty(), empty(), empty()],
            0,
        );
        StockSkeleton::from_slice(&bytes).unwrap()
    }

    /// MAP-102: the converted skeleton's bind matrices and its joint matrices at the start, middle and end frames
    /// match the stock evaluation within 1e-4; a skeleton whose bind or keys differ fails each check. The stock
    /// joint reader and the converter's skeleton mapping.
    #[test]
    fn map_102_bind_and_animated_joint_matrices() {
        let source = stock([0.0, 1.0, 0.5], [3.0, 2.0, 1.0]);
        let (skeleton, timeline, _) = map_skeleton(&source).unwrap();
        let mut counts = Default::default();
        check_bind(&source, &skeleton).unwrap();
        compare_joint_matrices(&source, &skeleton, &timeline, vec![0.0, 1.0, 2.0], &mut counts).unwrap();

        let moved_child = stock([0.0, 1.0, 0.6], [3.0, 2.0, 1.0]);
        assert_eq!(
            check_bind(&moved_child, &skeleton),
            Err("MAP-102 bind matrices differ")
        );
        let other_keys = stock([0.0, 1.0, 0.5], [3.0, 2.0, 1.5]);
        check_bind(&other_keys, &skeleton).unwrap();
        assert_eq!(
            compare_joint_matrices(
                &other_keys,
                &skeleton,
                &timeline,
                vec![0.0, 1.0, 2.0],
                &mut counts
            ),
            Err("MAP-102 animated joint matrices differ")
        );
    }
}
