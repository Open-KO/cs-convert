//! MAP-463's settings translation check through the public command with synthetic inputs.

use std::process::Command;

#[test]
fn t_kop_29_settings_cli_accepts_positional_registry_and_low_memory() {
    let tmp = tempfile::tempdir().unwrap();
    let ini = tmp.path().join("options.ini");
    let registry = tmp.path().join("registry.toml");
    std::fs::write(&ini, "[Sound]\nDuplicate=1\n[Effect]\nCount=1860\n").unwrap();
    std::fs::write(&registry, "[registry]\nCameraMode=1\nSelectServer=8\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_cs-convert"))
        .arg("settings")
        .arg(&ini)
        .arg(&registry)
        .arg("--low-memory")
        .output()
        .unwrap();
    assert!(output.status.success());
    let document: toml::Table = toml::from_slice(&output.stdout).unwrap();
    let settings = document["settings"].as_table().unwrap();
    assert_eq!(settings["state.camera_view"].as_str(), Some("first_person"));
    assert_eq!(settings["state.last_world_group"].as_integer(), Some(8));
    assert_eq!(settings["effects.primitive_limit"].as_integer(), Some(1000));
    assert_eq!(settings["custom.sound_duplicate"].as_bool(), Some(false));
}
