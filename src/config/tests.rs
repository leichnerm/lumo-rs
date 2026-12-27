use super::*;
use serde_json::json;

#[test]
fn patch_validates_and_preserves_unedited_sections() -> Result<()> {
    let defaults = Settings::default();
    defaults.validate()?;
    let edited = defaults.apply(json!({ "lighting": { "brightness": 0.25 } }))?;
    assert_eq!(edited.revision, 1);
    assert_eq!(edited.lighting.brightness, 0.25);
    assert_eq!(edited.room.lights.len(), 4);
    assert!(
        edited
            .apply(json!({ "lighting": { "brightness": 2 } }))
            .is_err()
    );
    assert!(
        edited
            .apply(json!({ "room": { "size": [0.1, 0.1, 0.1] } }))
            .is_err()
    );
    assert!(
        edited
            .apply(json!({ "calibration": { "corners": [[0,0],[1,1],[1,0],[0,1]] } }))
            .is_err()
    );
    assert!(edited.apply(json!({ "server": { "lan": true } })).is_err());
    Ok(())
}

#[test]
fn preserves_malformed_data_and_refuses_a_newer_schema() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("settings.json");
    fs::write(&path, b"incomplete JSON{")?;
    assert_eq!(load(&path)?.schema_version, 1);
    let backup = fs::read_dir(directory.path())?
        .filter_map(Result::ok)
        .find(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("lumo-config-malformed-")
        })
        .context("missing malformed backup")?;
    assert_eq!(fs::read(backup.path())?, b"incomplete JSON{");

    let newer = br#"{"schemaVersion":2}"#;
    fs::write(&path, newer)?;
    assert!(load(&path).is_err());
    assert_eq!(fs::read(&path)?, newer);
    Ok(())
}

#[test]
fn validation_failure_keeps_the_existing_configuration_file() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("settings.json");
    let source = br#"{"schemaVersion":1,"room":{}}"#;
    fs::write(&path, source)?;
    assert!(load(&path).is_err());
    assert_eq!(fs::read(&path)?, source);
    Ok(())
}

#[test]
fn profiles_preserve_existing_custom_geometry() -> Result<()> {
    let mut legacy = serde_json::to_value(Settings::default())?;
    legacy["analysis"]
        .as_object_mut()
        .unwrap()
        .remove("profile");
    legacy["analysis"]["size"] = json!([222, 111]);
    let settings: Settings = serde_json::from_value(legacy)?;
    assert_eq!(settings.analysis.profile, Profile::Custom);
    for (profile, size, grid, rate) in [
        (Profile::Eco, [160, 90], [16, 9], 30),
        (Profile::Balanced, [240, 135], [24, 14], 30),
        (Profile::Quality, [320, 180], [32, 18], 60),
        (Profile::Detail, [480, 270], [48, 27], 60),
        (Profile::HighDetail, [640, 360], [64, 36], 60),
    ] {
        let saved = settings.apply(json!({"analysis":{"profile":profile}}))?;
        let effective = saved.analysis.effective(saved.analysis.profile);
        assert_eq!(
            (effective.size, effective.grid, effective.max_fps),
            (size, grid, rate)
        );
        let restored = saved.apply(json!({"analysis":{"profile":"custom"}}))?;
        assert_eq!(restored.analysis, settings.analysis);
    }
    assert!(
        settings
            .apply(json!({"analysis":{"profile":"unknown"}}))
            .is_err()
    );
    Ok(())
}

#[test]
fn legacy_screens_keep_urls_and_survive_room_edits() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("settings.json");
    let mut legacy = serde_json::to_value(Settings::default())?;
    legacy.as_object_mut().unwrap().remove("devices");
    fs::write(&path, serde_json::to_vec(&legacy)?)?;
    let settings = load(&path)?;
    assert_eq!(settings.devices.len(), 4);
    assert_eq!(settings.devices[0].id, "left");
    assert_eq!(settings.devices[0].light.as_deref(), Some("left"));
    let edited = settings.apply(json!({"room":{"lights":[]}}))?;
    assert!(edited.devices.iter().all(|d| d.light.is_none()));
    let empty = edited.apply(json!({"devices":[]}))?;
    save(&path, &empty)?;
    assert!(load(&path)?.devices.is_empty());
    Ok(())
}

#[test]
fn devices_can_share_lights_but_require_distinct_endpoints() -> Result<()> {
    let settings = Settings::default();
    let mut devices = json!([
        {"name":"Phone","id":"phone","target":{"provider":"screen"},"light":"left"},
        {"name":"Lamp","id":"lamp","target":{"provider":"hue","area":"11111111-2222-3333-4444-555555555555","channel":2},"light":"left"}
    ]);
    let apply = |devices: &Value| settings.apply(json!({"devices":devices}));
    assert_eq!(apply(&devices)?.devices.len(), 2);
    devices[0]["id"] = json!("lamp");
    assert!(apply(&devices).is_err());
    devices[0]["id"] = json!("phone");
    devices[0]["light"] = json!("missing");
    assert!(apply(&devices).is_err());
    devices[0]["light"] = Value::Null;
    devices[0]["target"] = devices[1]["target"].clone();
    assert!(apply(&devices).is_err());
    Ok(())
}

#[test]
fn legacy_lighting_enables_algorithms_and_partial_edits_preserve_other_choices() -> Result<()> {
    let mut legacy = serde_json::to_value(Settings::default())?;
    legacy["lighting"]
        .as_object_mut()
        .unwrap()
        .remove("algorithms");
    let settings: Settings = serde_json::from_value(legacy)?;
    assert_eq!(settings.lighting.algorithms, Algorithms::default());
    let saved = settings
        .apply(json!({"lighting":{"algorithms":{"motion":false}}}))?
        .apply(json!({"lighting":{"algorithms":{"flashDetection":false}}}))?;
    assert!(!saved.lighting.algorithms.motion && !saved.lighting.algorithms.flash_detection);
    assert!(saved.lighting.algorithms.base_colors && saved.lighting.algorithms.optical_flow);
    assert!(
        saved
            .apply(json!({"lighting":{"algorithms":{"motion":1}}}))
            .is_err()
    );
    Ok(())
}

#[test]
fn strips_validate_geometry_budget_and_round_trip() -> Result<()> {
    let settings = Settings::default();
    let mut lights = serde_json::to_value(&settings.room.lights)?;
    lights[0]["position"] = json!([0, 0, 0]);
    lights[0]["strip"] = json!({"mode":"addressable","count":51,"spacingMm":100,"pitch":0,"yaw":0});
    let valid = settings.apply(json!({"room":{"lights":lights}}))?;
    let saved: Settings = serde_json::from_value(serde_json::to_value(&valid)?)?;
    assert_eq!(saved.room.lights[0].strip, valid.room.lights[0].strip);
    for (field, value) in [
        ("count", 0),
        ("count", 52),
        ("spacingMm", 0),
        ("yaw", 90),
        ("pitch", 91),
    ] {
        let mut bad = lights.clone();
        bad[0]["strip"][field] = json!(value);
        assert!(settings.apply(json!({"room":{"lights":bad}})).is_err());
    }
    lights[0]["strip"]["count"] = json!(600);
    lights[0]["strip"]["spacingMm"] = json!(1);
    lights[1]["strip"] = lights[0]["strip"].clone();
    assert!(settings.apply(json!({"room":{"lights":lights}})).is_err());
    Ok(())
}

#[test]
fn matrix_geometry_and_budget_survive_round_trip() -> Result<()> {
    let settings = Settings::default();
    let mut lights = serde_json::to_value(&settings.room.lights)?;
    lights[0]["position"] = json!([0, 0, 0]);
    lights[0]["strip"] = json!({"mode":"addressable","count":6,"spacingMm":100,"pitch":0,"yaw":0,
        "matrix":{"columns":3,"rows":2,"serpentine":true}});
    let saved = settings.apply(json!({"room":{"lights":lights}}))?;
    let restored: Settings = serde_json::from_value(serde_json::to_value(&saved)?)?;
    let mut strip = restored.room.lights[0].strip.clone().unwrap();
    assert_eq!(strip.position([0.; 3], 0), [-0.1, 0.05, 0.]);
    assert_eq!(strip.position([0.; 3], 5), [-0.1, -0.05, 0.]);
    strip.matrix.as_mut().unwrap().serpentine = false;
    assert_eq!(strip.position([0.; 3], 5), [0.1, -0.05, 0.]);
    strip.matrix.as_mut().unwrap().tilt = 90.;
    assert_eq!(strip.position([0.; 3], 5)[2], -0.05);
    for patch in [
        json!({"columns":0}),
        json!({"rows":3}),
        json!({"tilt":91}),
        json!({"rows":usize::MAX}),
    ] {
        let mut bad = lights.clone();
        bad[0]["strip"]["matrix"]
            .as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        assert!(settings.apply(json!({"room":{"lights":bad}})).is_err());
    }
    // Both wire ends fit on the left, but the right corners cross the wall.
    lights[0]["position"] = json!([2.45, 0, 0]);
    assert!(settings.apply(json!({"room":{"lights":lights}})).is_err());
    lights[0]["position"] = json!([0, 0, 0]);
    lights[1]["strip"] = json!({"mode":"addressable","count":1020,"spacingMm":1,"pitch":0,"yaw":0});
    assert!(settings.apply(json!({"room":{"lights":lights}})).is_err());
    Ok(())
}

#[test]
fn connected_panels_validate_full_edges_and_room_bounds() -> Result<()> {
    let settings = Settings::default();
    let mut lights = serde_json::to_value(&settings.room.lights)?;
    lights[0]["position"] = json!([0, 0, 0]);
    lights[0]["strip"] = json!({"mode":"addressable","count":2,"spacingMm":100,"pitch":90,"yaw":0,
        "panels":{"tilt":0,"tiles":[{"x":0,"y":0,"angle":0,"sides":4},
          {"x":1,"y":0,"angle":0,"sides":4}]}});
    let saved = settings.apply(json!({"room":{"lights":lights}}))?;
    let restored: Settings = serde_json::from_value(serde_json::to_value(&saved)?)?;
    let strip = restored.room.lights[0].strip.as_ref().unwrap();
    assert_eq!(strip.position([0.; 3], 1)[1], 0.1);
    for x in [0., 0.9, 1.1] {
        let mut bad = lights.clone();
        bad[0]["strip"]["panels"]["tiles"][1]["x"] = json!(x);
        assert!(settings.apply(json!({"room":{"lights":bad}})).is_err());
    }
    lights[0]["position"] = json!([2.48, 0, 0]);
    assert!(settings.apply(json!({"room":{"lights":lights}})).is_err());
    Ok(())
}

#[test]
fn image_settings_survive_profiles_and_default_to_neutral() -> Result<()> {
    let defaults = Settings::default();
    let mut legacy = serde_json::to_value(&defaults.analysis)?;
    for key in ["brightness", "saturation"] {
        legacy.as_object_mut().unwrap().remove(key);
        for value in [-0.01, 2.01] {
            assert!(
                defaults
                    .apply(json!({"analysis": { (key): value }}))
                    .is_err()
            );
        }
    }
    assert_eq!(
        serde_json::from_value::<Analysis>(legacy)?,
        defaults.analysis
    );
    let edited = defaults.apply(json!({"analysis": {
        "brightness": 1.5, "saturation": 0.25, "detectBars": false
    }}))?;
    let effective = edited.analysis.effective(Profile::Eco);
    assert_eq!((effective.brightness, effective.saturation), (1.5, 0.25));
    assert!(!effective.detect_bars);
    Ok(())
}

#[test]
fn wled_binding_requires_one_matching_rgb_fixture() -> Result<()> {
    let settings = Settings::default();
    let mut lights = serde_json::to_value(&settings.room.lights)?;
    lights[0]["position"] = json!([0, 0, 0]);
    let device = json!({"id":"ddp","name":"Desk","light":lights[0]["id"],"target":{
        "provider":"wled","ip":"192.168.1.42","count":6,"fps":60,"enabled":true,
        "vertical":false,"bottom":false,"right":false,"reverse":false,"stop":"restore"}});
    assert!(settings.apply(json!({"devices":[device]})).is_err());
    lights[0]["strip"] = json!({"mode":"addressable","count":6,"spacingMm":100,"pitch":0,"yaw":0});
    let saved = settings.apply(json!({"room":{"lights":lights},"devices":[device]}))?;
    let restored: Settings = serde_json::from_value(serde_json::to_value(&saved)?)?;
    assert_eq!(saved.devices, restored.devices);
    for (field, v) in [
        ("count", json!(7)),
        ("fps", json!(61)),
        ("ip", json!("8.8.8.8")),
    ] {
        let mut invalid = device.clone();
        invalid["target"][field] = v;
        assert!(saved.apply(json!({"devices":[invalid]})).is_err());
    }
    let mut duplicate = device.clone();
    duplicate["id"] = json!("second");
    duplicate["target"]["fps"] = json!(30);
    assert!(saved.apply(json!({"devices":[device,duplicate]})).is_err());
    Ok(())
}

#[test]
fn music_levels_inherit_validate_and_persist() -> Result<()> {
    let old = Settings::default();
    assert_eq!(old.lighting.levels(true), old.lighting.levels(false));
    let next = old.apply(json!({"lighting":{"musicLevels":{"brightness":0.0,"dynamics":0.8}}}))?;
    assert!(
        next.apply(json!({"lighting":{"musicLevels":{"brightness":1.1}}}))
            .is_err()
    );
    let saved: Settings = serde_json::from_value(json!(next))?;
    assert_eq!(saved.lighting.levels(false), old.lighting.levels(false));
    assert_eq!(
        saved.lighting.levels(true),
        Levels {
            brightness: 0.,
            dynamics: 0.8
        }
    );
    Ok(())
}

#[test]
fn live_choices_validate_and_round_trip() -> Result<()> {
    let settings=Settings::default().apply(json!({"lighting":{"movieStyle":"aurora","spectrumLayout":"waterfall","favoriteStyles":["echo","relief"],"favoritePalettes":["Lagoon","Ember"]}}))?;
    let restored: Settings = serde_json::from_value(serde_json::to_value(&settings)?)?;
    assert_eq!(restored.lighting, settings.lighting);
    for invalid in [
        json!({"favoriteStyles":["studio"]}),
        json!({"favoriteStyles":["flow","flow"]}),
        json!({"favoritePalettes":["unknown"]}),
        json!({"favoritePalettes":["Frost","Frost"]}),
        json!({"spectrumLayout":"bad"}),
    ] {
        assert!(settings.apply(json!({"lighting":invalid})).is_err());
    }
    Ok(())
}
