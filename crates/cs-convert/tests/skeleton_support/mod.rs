#![allow(dead_code)]

use std::{path::Path, process::Command};

pub fn cli(args: &[&str], path: &Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_cs-convert"))
        .args(args)
        .arg(path)
        .output()
        .unwrap()
}

pub fn convert(client: &Path, out: &Path, jobs: &str, all: bool) -> bool {
    let mut command = Command::new(env!("CARGO_BIN_EXE_cs-convert"));
    command
        .args(["convert", "--client"])
        .arg(client)
        .arg("--out")
        .arg(out)
        .args(["--only", "n3joint,n3anim", "--jobs", jobs, "--strict"]);
    if all {
        command.arg("--all");
    }
    command.output().unwrap().status.success()
}

pub fn words<const N: usize>(bytes: &mut Vec<u8>, values: [f32; N]) {
    for value in values {
        bytes.extend(value.to_le_bytes());
    }
}

pub fn string(bytes: &mut Vec<u8>, text: &[u8]) {
    bytes.extend((text.len() as i32).to_le_bytes());
    bytes.extend(text);
}

pub fn track<const N: usize>(rate: f32, keys: &[[f32; N]]) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend((keys.len() as i32).to_le_bytes());
    if !keys.is_empty() {
        bytes.extend(u32::from(N == 4).to_le_bytes());
        words(&mut bytes, [rate]);
        for &key in keys {
            words(&mut bytes, key);
        }
    }
    bytes
}

pub struct Joint<'a> {
    pub name: &'a [u8],
    pub position: [f32; 3],
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
    pub children: i32,
}

impl Default for Joint<'_> {
    fn default() -> Self {
        Self {
            name: b"",
            position: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0; 3],
            children: 0,
        }
    }
}

pub fn joint(bytes: &mut Vec<u8>, joint: Joint<'_>, tracks: &[Vec<u8>]) {
    string(bytes, joint.name);
    words(bytes, joint.position);
    words(bytes, joint.rotation);
    words(bytes, joint.scale);
    for track in tracks {
        bytes.extend(track);
    }
    bytes.extend(joint.children.to_le_bytes());
}

pub fn empty() -> Vec<u8> {
    0i32.to_le_bytes().to_vec()
}

pub fn clip(
    bytes: &mut Vec<u8>,
    [
        start,
        end,
        rate,
        trail_start,
        trail_end,
        sound0,
        sound1,
        blend_time,
    ]: [f32; 8],
    flags: i32,
    hit: [f32; 2],
    name: &[u8],
) {
    bytes.extend(7u32.to_le_bytes()); // ignored word
    words(
        bytes,
        [
            start,
            end,
            rate,
            trail_start,
            trail_end,
            sound0,
            sound1,
            blend_time,
        ],
    );
    bytes.extend(flags.to_le_bytes());
    words(bytes, hit);
    string(bytes, name);
}
