use std::process::Command;

#[test]
fn sftp_uses_the_rustcrypto_transport_without_native_assembly_backends() {
  // Inspect the resolved dependencies, including build scripts.
  let output = Command::new(env!("CARGO"))
    .current_dir(env!("CARGO_MANIFEST_DIR"))
    .args([
      "tree",
      "--locked",
      "--offline",
      "--package",
      "review-storage",
      "--edges",
      "normal,build",
      "--prefix",
      "none",
    ])
    .output()
    .expect("inspect the locked storage graph");
  assert!(
    output.status.success(),
    "cannot resolve storage dependencies"
  );
  let tree = String::from_utf8(output.stdout).unwrap();
  let packages = tree
    .lines()
    .filter_map(|line| line.split_whitespace().next())
    .collect::<std::collections::BTreeSet<_>>();
  assert!(packages.contains("opendal-service-sftp"));
  assert!(packages.contains("nordisk-russh"));
  for name in packages {
    assert!(
      !name.starts_with("aws-lc-") && name != "ring",
      "unexpected SSH crypto dependency {name}"
    );
  }
}
