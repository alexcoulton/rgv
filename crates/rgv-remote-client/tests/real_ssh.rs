//! Opens files through the real `ssh` program (ADR 0010, "Testing").
//!
//! Runs only when `RGV_TEST_SSH_TARGET` names a host `ssh` reaches without prompting
//! (`user@host` or `user@host:port`), with `rgv-serve` of this version at
//! `RGV_TEST_SERVE_COMMAND` there and this repository at the same absolute path. CI starts an
//! `sshd` on the runner and sets both; elsewhere the test reports that it was skipped.

use std::{path::Path, sync::Arc};

use rgv_core::{ContigId, GenomicInterval};
use rgv_hts::{
    AlignmentError, AlignmentSource as _, FastaReference, QueryOptions, ServedAlignmentBackend as _,
};
use rgv_remote_client::{
    ConnectError, Connection, ServedAlignmentSource, ServedLocation, SshConnector, Target,
};

/// The version `rgv-serve` reports: the one in its manifest.
fn serve_version() -> String {
    include_str!("../../../apps/rgv-serve/Cargo.toml")
        .lines()
        .find_map(|line| line.strip_prefix("version = \""))
        .and_then(|rest| rest.strip_suffix('"'))
        .expect("apps/rgv-serve/Cargo.toml names its version")
        .to_owned()
}

fn connector(command: String) -> SshConnector {
    SshConnector {
        program: "ssh".to_owned(),
        server_command: Arc::new(move |_| command.clone()),
        askpass: None,
    }
}

#[test]
fn files_open_and_answer_through_real_ssh() {
    let Ok(target) = std::env::var("RGV_TEST_SSH_TARGET") else {
        eprintln!("skipped: RGV_TEST_SSH_TARGET is not set");
        return;
    };
    let command = std::env::var("RGV_TEST_SERVE_COMMAND").unwrap_or_else(|_| "rgv-serve".into());
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let bam = repository.join("benchmarks/data/variants.bam");
    let fasta = repository.join("benchmarks/data/variants.fa");
    let location = |path: &Path| {
        ServedLocation::parse(&format!("rgv+ssh://{target}{}", path.display())).unwrap()
    };

    let client =
        rgv_remote_client::Client::new(Arc::new(connector(command.clone())), serve_version());
    let mut served = ServedAlignmentSource::open(
        Arc::clone(&client),
        &location(&bam),
        &rgv_hts::AlignmentOpenOptions::default(),
    )
    .unwrap_or_else(|error| panic!("opening over ssh failed: {error}"));
    let mut local =
        rgv_hts::ProductionAlignmentSource::open(&bam, &rgv_hts::AlignmentOpenOptions::default())
            .unwrap();
    assert_eq!(served.reference_dictionary(), local.reference_dictionary());
    let interval = GenomicInterval::new(ContigId::new(0), 9_000, 11_000).unwrap();
    let options = QueryOptions::default();
    assert_eq!(
        served.query(interval, options.clone(), &|| true).unwrap(),
        local.query(interval, options, &|| true).unwrap()
    );
    let welcome = client.connections()[0].welcome().cloned().unwrap();
    assert_eq!(welcome.rgv_version, serve_version());

    // The reference through the registered opener path.
    rgv_remote_client::install(&client);
    let served_fasta = FastaReference::open(location(&fasta).to_string()).unwrap();
    let local_fasta = FastaReference::open(&fasta).unwrap();
    assert_eq!(
        served_fasta.fetch(interval).unwrap(),
        local_fasta.fetch(interval).unwrap()
    );

    // A wrong version is refused with a message naming both.
    let parsed = location(&bam).target;
    let refused = Connection::open(&parsed, &connector(command.clone()), "0.0.0-mismatch")
        .err()
        .expect("a different version is refused");
    assert!(matches!(refused, ConnectError::Refused(_)), "{refused}");

    // A missing server program surfaces ssh's own message.
    let missing = Connection::open(
        &parsed,
        &connector("/nonexistent/rgv-serve".to_owned()),
        &serve_version(),
    )
    .err()
    .expect("a missing rgv-serve cannot answer");
    assert!(
        matches!(&missing, ConnectError::Closed { diagnostics, .. } if !diagnostics.trim().is_empty()),
        "{missing}"
    );

    // An unreachable host fails promptly instead of hanging.
    let unreachable = Target {
        user: None,
        host: "rgv-test-unreachable.invalid".to_owned(),
        port: None,
    };
    let error = Connection::open(&unreachable, &connector(command), &serve_version())
        .err()
        .expect("an unknown host cannot be reached");
    let error: AlignmentError = error.into();
    assert!(!error.to_string().is_empty());
}
