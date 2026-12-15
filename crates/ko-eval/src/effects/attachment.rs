//! Joint attachments and the weapon glow (51e §3–4).

use std::f32::consts::PI;

use super::math::*;
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Behaviour {
    Always,
    Moving,
    Periodic,
}

#[derive(Clone, Copy, Debug)]
pub struct PlugEntry {
    pub joint: i32,
    pub offset: Vec3,
    pub direction: Vec3,
    pub scale: f32,
    pub behaviour: Behaviour,
    /// Costume plug, subject to the weapon effects setting.
    pub costume: bool,
}

pub struct Attachment<'a> {
    pub instance: Instance<'a>,
    entry: PlugEntry,
    elapsed: f32,
    stopped: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AttachmentFrame {
    pub visible: bool,
    pub bundle: Frame,
}

impl<'a> Attachment<'a> {
    pub fn new(bundle: Bundle<'a>, entry: PlugEntry, draws: &mut Draws<'_>) -> Result<Self, Error> {
        let mut instance = Instance::new(bundle, InstanceKind::Direct, draws)?;
        instance.placement.scale = entry.scale;
        instance.start();
        Ok(Self {
            instance,
            entry,
            elapsed: 0.0,
            stopped: false,
        })
    }

    pub fn stop(&mut self) {
        self.stopped = true;
        self.instance.stop();
    }

    /// Joint matrices are in owner space, in file order. A missing joint skips the entry.
    pub fn advance(
        &mut self,
        dt: f32,
        joints: &[Matrix],
        owner: PlugOwner,
        camera: Camera,
        scene: &impl Scene,
        draws: &mut Draws<'_>,
    ) -> Result<Option<AttachmentFrame>, Error> {
        check_dt(dt)?;
        let Some(joint) = usize::try_from(self.entry.joint).ok().and_then(|i| joints.get(i)) else {
            return Ok(None);
        };
        let world = compose(*joint, owner.world);
        let elapsed = self.elapsed + dt;
        let bundle = self.instance.transaction(draws, |instance, draws| {
            if !self.stopped
                && self.entry.behaviour == Behaviour::Periodic
                && (elapsed / 6.0).floor() > (self.elapsed / 6.0).floor()
            {
                instance.start();
            }
            instance.placement.position = point(self.entry.offset, world);
            instance.placement.direction = direction(apply(self.entry.direction, basis(world)), FORWARD);
            instance.step(dt, camera, scene, draws)
        })?;
        self.elapsed = elapsed;
        let visible = (self.entry.behaviour != Behaviour::Moving || owner.moving)
            && (!self.entry.costume || owner.weapon_effects);
        Ok(Some(AttachmentFrame { visible, bundle }))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlugOwner {
    pub world: Matrix,
    pub moving: bool,
    pub weapon_effects: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WeaponVisuals {
    pub glow: u32,
    pub tail: Option<u32>,
    pub trail_argb: u32,
    pub hit: Option<u32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WeaponItem {
    pub class: u32,
    /// The item's second effect column, before division by 1000.
    pub effect_column: u32,
    pub extension_effect: u32,
    pub extension_has_base: bool,
    pub magic_kind: u32,
    /// Fire, ice, lightning, poison damage.
    pub damage: [u32; 4],
}

impl WeaponItem {
    pub fn visuals(self) -> Result<WeaponVisuals, Error> {
        let e = self.effect_column / 1000;
        let x = self.extension_effect;
        let [fire, ice, lightning, poison] = self.damage;
        let glow = if e == 0 || x == 0 {
            x
        } else if self.class == 110 && fire == 0 && ice == 0 && lightning == 0 {
            // 51e §4 (Q-1896): a staff with no fire, ice or lightning damage has no glow.
            0
        } else if self.class == 110 {
            // The strongest element; a tie goes to the earlier of fire, ice and lightning.
            let offset = if fire >= ice && fire >= lightning {
                0
            } else if ice >= lightning {
                10
            } else {
                20
            };
            e.checked_add(offset).ok_or(Error::Invalid("glow ID"))?
        } else if !self.extension_has_base {
            e
        } else {
            x
        };
        let threshold = if matches!(self.magic_kind, 4 | 6 | 11 | 12) {
            1
        } else {
            64
        };
        let trail_argb = if fire >= threshold {
            0xffffff00
        } else if ice >= threshold {
            0xffb4c8ff
        } else if lightning >= threshold {
            0xff1e96f0
        } else if poison >= threshold {
            0xffff00ff
        } else {
            u32::MAX
        };
        let tail = (glow > 0)
            .then(|| glow.checked_add(1).ok_or(Error::Invalid("tail ID")))
            .transpose()?;
        let hit = hit_id(x)?;
        Ok(WeaponVisuals {
            glow,
            tail,
            trail_argb,
            hit,
        })
    }
}

/// Weapon hit at a melee strike. None selects the caller's blood effect.
pub fn weapon_hit_effect(right: Option<WeaponItem>, left: Option<WeaponItem>) -> Result<Option<u32>, Error> {
    hit_id(right.or(left).map_or(0, |item| item.extension_effect))
}

fn hit_id(extension: u32) -> Result<Option<u32>, Error> {
    (extension != 0)
        .then(|| extension.checked_add(2).ok_or(Error::Invalid("hit ID")))
        .transpose()
}

/// The mesh metadata from the stock weapon plug, in its local frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlowMesh {
    pub bounds: Bounds,
    pub first_normal: Vec3,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlowLayer {
    pub matrix: Matrix,
    pub texture: TextureFrame,
    pub material: Material,
    pub lod_distance: f32,
    pub sort_distance: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GlowFrame {
    pub visible: bool,
    pub skin_clock: f32,
    pub layers: Option<[GlowLayer; 3]>,
    pub tails: [Frame; 2],
}

pub struct Glow<'a> {
    skin: Instance<'a>,
    tails: [Instance<'a>; 2],
    mesh: GlowMesh,
}

impl<'a> Glow<'a> {
    /// Cursors correspond to skin, first tail and second tail in that order.
    pub fn new(
        skin: Bundle<'a>,
        tail: Bundle<'a>,
        mesh: GlowMesh,
        draws: &mut [Draws<'_>; 3],
    ) -> Result<Self, Error> {
        let [mut skin_draws, mut first_draws, mut second_draws] = *draws;
        let mut skin = Instance::new(skin, InstanceKind::Direct, &mut skin_draws)?;
        skin.start();
        let part = skin
            .parts
            .first_mut()
            .filter(|part| part.slot == 0 && matches!(part.part.kind, PartKind::Billboard(_)))
            .ok_or(Error::Invalid("glow skin slot 0"))?;
        part.set_clock(skin_draws.take(1000)? as f32 / 100.0);
        let mut tails = [
            Instance::new(tail, InstanceKind::Copy, &mut first_draws)?,
            Instance::new(tail, InstanceKind::Copy, &mut second_draws)?,
        ];
        let [_, y, z] = mesh.bounds.size();
        for tail in &mut tails {
            tail.placement.target_scale = (y + z) * 0.7;
            tail.start();
        }
        *draws = [skin_draws, first_draws, second_draws];
        Ok(Self { skin, tails, mesh })
    }

    pub fn advance(
        &mut self,
        dt: f32,
        world: Matrix,
        visible: bool,
        camera: Camera,
        scene: &impl Scene,
        draws: &mut [Draws<'_>; 3],
    ) -> Result<GlowFrame, Error> {
        check_dt(dt)?;
        let [mut skin_draws, mut first_draws, mut second_draws] = *draws;
        let (mut skin, mut tails) = (self.skin.clone(), self.tails.clone());
        skin.placement.position = origin(world);
        skin.step(dt, camera, scene, &mut skin_draws)?;
        let [first, second] = &mut tails;
        let first_frame = self.step_tail(first, dt, world, (camera, scene), &mut first_draws)?;
        let second_frame = self.step_tail(second, dt, world, (camera, scene), &mut second_draws)?;

        let layers = if visible {
            self.layers(&skin, world, camera)
        } else {
            None
        };
        let skin_clock = skin.clock;
        (self.skin, self.tails) = (skin, tails);
        *draws = [skin_draws, first_draws, second_draws];
        Ok(GlowFrame {
            visible,
            skin_clock,
            layers,
            tails: [first_frame, second_frame],
        })
    }

    fn step_tail(
        &self,
        tail: &mut Instance<'_>,
        dt: f32,
        world: Matrix,
        (camera, scene): (Camera, &impl Scene),
        draws: &mut Draws<'_>,
    ) -> Result<Frame, Error> {
        let [z, y, x] = [draws.take(50)?, draws.take(50)?, draws.take(50)?];
        let fraction = [x, y, z].map(|value| 0.25 + value as f32 * 0.01);
        tail.placement.position = point(
            add(self.mesh.bounds.min, mul(fraction, self.mesh.bounds.size())),
            world,
        );
        tail.step(dt, camera, scene, draws)
    }

    fn layers(&self, skin: &Instance<'_>, world: Matrix, camera: Camera) -> Option<[GlowLayer; 3]> {
        let part = skin.parts.first()?;
        if !matches!(part.state, State::Live | State::Dying) {
            return None;
        }
        let (frame, count) = part.billboard_texture()?;
        let index = frame.index?;
        let offset = 0.07 * (skin.clock * 1.2).fract() - 0.035;
        let distance = length(sub(camera.eye, origin(world)));
        let mut material = part.part.common.material;
        material.render_flags |= 0x4;
        Some(std::array::from_fn(|layer| {
            let (yaw, translation) = [(0.0, 0.0), (-PI / 36.0, offset), (PI / 36.0, -offset)][layer];
            let local = matrix(rotation(UP, yaw), scale(self.mesh.first_normal, translation));
            GlowLayer {
                matrix: compose(local, world),
                texture: part
                    .part
                    .common
                    .textures
                    .sample(((u64::from(index) + layer as u64) % u64::from(count)) as u32),
                material,
                lod_distance: distance * camera.fov,
                sort_distance: distance + self.mesh.bounds.size()[1],
            }
        }))
    }
}
