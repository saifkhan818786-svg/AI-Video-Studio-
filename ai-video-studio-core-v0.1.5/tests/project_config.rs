use avs_core::{ProjectConfig, Store};

#[test]
fn project_configuration_round_trips_from_authoritative_database() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("config.avs");
    let expected = ProjectConfig {
        fps_num: 30_000,
        fps_den: 1_001,
        sample_rate: 48_000,
    };

    let store = Store::create(&path, "Config Test", expected).unwrap();
    assert_eq!(store.config().unwrap(), expected);
    store.save().unwrap();
    store.close().unwrap();

    let reopened = Store::open(&path).unwrap();
    assert_eq!(reopened.config().unwrap(), expected);
    reopened.close().unwrap();
}
