//! The torrent session must never look for a desktop "project directory" (the `directories`
//! crate's XDG config path): on Android that fails with "cannot determine project directory for
//! com.rqbit.dht" and the whole session refuses to start (Rez's phone, 2026-12-21). Both the
//! session state and the DHT routing-table cache live in the folder Prism hands over.
use librqbit::DhtSessionConfig;
use prism_torrent::{DhtPersistenceConfig, session_options};
use std::path::Path;

fn dht_config(opts: &librqbit::SessionOptions) -> &DhtSessionConfig {
    opts.dht.as_ref().expect("DHT stays enabled: magnets are resolved through it")
}

#[test]
fn the_dht_routing_table_is_persisted_in_the_folder_prism_owns() {
    let state = Path::new("/data/user/0/app.rism.manager/files/torrent-session");
    let opts = session_options(state, None, None);
    let dht = dht_config(&opts);
    let persistence: &DhtPersistenceConfig = dht.persistence.as_ref().expect("DHT persistence stays on (faster magnet lookups)");
    let file = persistence.config_filename.as_ref().expect("an explicit file: never the OS default");
    assert_eq!(file.as_path(), state.join("dht.json"), "inside the state dir, not a desktop project dir");
    // The session state lives in the same folder.
    match &opts.persistence {
        Some(librqbit::SessionPersistenceConfig::Json { folder }) => assert_eq!(folder.as_deref(), Some(state)),
        _ => panic!("expected JSON persistence in the state dir"),
    }
}

#[test]
fn the_dht_file_never_falls_back_to_the_directories_crate() {
    // Any state dir: the file is always derived from it, so no environment variable the
    // `directories` crate needs (XDG_CONFIG_HOME, HOME) is ever consulted on Android.
    for state in [Path::new("/tmp/x"), Path::new("/data/user/0/app/files/s")] {
        let opts = session_options(state, None, None);
        assert!(dht_config(&opts).persistence.as_ref().unwrap().config_filename.is_some());
    }
}

#[tokio::test]
async fn the_session_starts_with_those_options_on_this_host() {
    // The same options Prism uses must bring a session up (the DHT file is writable there).
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("torrent-session");
    std::fs::create_dir_all(&state).unwrap();
    // DHT itself stays off in this host test (it would reach the network); everything else is
    // exactly what the phone gets.
    let opts = librqbit::SessionOptions { dht: None, ..session_options(&state, None, None) };
    let session = librqbit::Session::new_with_opts(dir.path().join("out"), opts).await.unwrap();
    session.stop().await;
}
