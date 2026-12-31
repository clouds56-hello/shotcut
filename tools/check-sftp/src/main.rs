//! Inspect the locked Windows SFTP sources before building the editor.
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{
  collections::{HashMap, HashSet},
  fs,
  io::Read,
  path::{Path, PathBuf},
  process::Command,
};

const TARGET: &str = "x86_64-pc-windows-msvc";
const PROVIDERS: [&str; 4] = ["russh", "russh-util", "ssh-cipher", "aes-gcm"];
const CRATES_IO: &str = "registry+https://github.com/rust-lang/crates.io-index";

#[derive(Deserialize)]
struct Graph {
  workspace_root: PathBuf,
  packages: Vec<Package>,
  resolve: Resolution,
}

#[derive(Deserialize)]
struct Package {
  id: String,
  name: String,
  version: String,
  source: Option<String>,
  manifest_path: PathBuf,
  targets: Vec<Target>,
}

#[derive(Deserialize)]
struct Target {
  kind: Vec<String>,
}

#[derive(Deserialize)]
struct Resolution {
  nodes: Vec<Node>,
}

#[derive(Deserialize)]
struct Node {
  id: String,
  deps: Vec<Edge>,
}

#[derive(Deserialize)]
struct Edge {
  pkg: String,
  dep_kinds: Vec<Dependency>,
}

#[derive(Deserialize)]
struct Dependency {
  kind: Option<String>,
}

fn binary_header(path: &Path) -> Result<bool> {
  // Read at most a COFF header. An object can be packaged under any name.
  let mut header = Vec::with_capacity(20);
  fs::File::open(path)?.take(20).read_to_end(&mut header)?;
  let signatures: &[&[u8]] = &[
    b"MZ",
    b"\x7fELF",
    b"!<arch>\n",
    b"!<thin>\n",
    b"\0asm",
    b"BC\xc0\xde",
    b"\xfe\xed\xfa\xce",
    b"\xce\xfa\xed\xfe",
    b"\xfe\xed\xfa\xcf",
    b"\xcf\xfa\xed\xfe",
    b"\xca\xfe\xba\xbe",
  ];
  // x86, x64 or ARM64 COFF object with sections and no optional header.
  let coff = header.len() == 20
    && matches!(&header[..2], b"\x4c\x01" | b"\x64\x86" | b"\x64\xaa")
    && u16::from_le_bytes([header[2], header[3]]) > 0
    && header[16..18] == [0, 0];
  Ok(coff || signatures.iter().any(|prefix| header.starts_with(prefix)))
}

fn inspect(root: &Path) -> Result<usize> {
  ensure!(
    fs::symlink_metadata(root)?.is_dir(),
    "Check source directory {}",
    root.display()
  );
  let mut files = 0;
  for entry in fs::read_dir(root)? {
    let entry = entry?;
    let path = entry.path();
    let kind = entry.file_type()?;
    if kind.is_dir() {
      files += inspect(&path)?;
      continue;
    }
    ensure!(kind.is_file(), "Check source entry {}", path.display());
    let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
    let extension = name.rsplit_once('.').map(|(_, ext)| ext).unwrap_or("");
    ensure!(
      !matches!(
        extension,
        "o" | "obj" | "a" | "lib" | "exe" | "dll" | "so" | "dylib" | "pyd" | "rlib" | "wasm"
      ) && !name.contains(".so.")
        && !binary_header(&path).with_context(|| format!("Inspect {}", path.display()))?,
      "Check packaged binary {}",
      path.display()
    );
    files += 1;
  }
  Ok(files)
}

fn check(graph: Graph) -> Result<(usize, usize)> {
  let mut roots = graph
    .packages
    .iter()
    .filter(|p| p.name == "opendal-service-sftp");
  let root = roots.next().context("OpenDAL SFTP service missing")?;
  ensure!(roots.next().is_none(), "Multiple SFTP services");
  let packages: HashMap<_, _> = graph.packages.iter().map(|p| (&p.id, p)).collect();
  let nodes: HashMap<_, _> = graph.resolve.nodes.iter().map(|n| (&n.id, n)).collect();
  // Cargo resolves features across the workspace. Inspect shared dependencies
  // once, and include build dependencies even if the editor never links them.
  let mut pending = vec![&root.id];
  let mut seen = HashSet::new();
  let mut names = HashSet::new();
  let mut files = 0;
  while let Some(id) = pending.pop() {
    if !seen.insert(id) {
      continue;
    }
    let package = packages.get(id).context("Missing package")?;
    let name = package.name.as_str();
    names.insert(name);
    ensure!(
      !name.starts_with("aws-lc-") && !matches!(name, "ring" | "cc" | "cmake" | "nasm-rs"),
      "Unexpected native dependency {name}"
    );
    ensure!(
      !name.starts_with("nordisk-russh"),
      "Unexpected SSH fork {name}"
    );
    if name == "russh" {
      ensure!(
        package.source.is_none()
          && package.manifest_path == graph.workspace_root.join("vendor/russh/Cargo.toml"),
        "Expected the reviewed russh package in vendor/russh"
      );
    } else {
      ensure!(
        package.source.as_deref() == Some(CRATES_IO),
        "Unexpected package source for {name}"
      );
    }
    if PROVIDERS.contains(&name) {
      ensure!(
        !package
          .targets
          .iter()
          .flat_map(|t| &t.kind)
          .any(|kind| kind == "custom-build"),
        "Unexpected build script in {name}"
      );
      println!("{name} {}", package.version);
    }
    let dir = package
      .manifest_path
      .parent()
      .context("Missing crate directory")?;
    files += inspect(dir).with_context(|| format!("Inspect {name}"))?;
    for edge in &nodes.get(id).context("Missing dependencies")?.deps {
      if edge
        .dep_kinds
        .iter()
        .any(|d| d.kind.as_deref() != Some("dev"))
      {
        pending.push(&edge.pkg);
      }
    }
  }
  for name in PROVIDERS {
    ensure!(names.contains(name), "Missing SFTP dependency {name}");
  }
  Ok((seen.len(), files))
}

fn main() -> Result<()> {
  let output = Command::new(env!("CARGO"))
    .current_dir(env!("CARGO_MANIFEST_DIR"))
    .args([
      "metadata",
      "--locked",
      "--offline",
      "--format-version",
      "1",
      "--filter-platform",
      TARGET,
    ])
    .stderr(std::process::Stdio::inherit())
    .output()?;
  ensure!(
    output.status.success(),
    "Fetch the locked packages with cargo fetch --locked --target {TARGET}"
  );
  let (packages, files) = check(serde_json::from_slice(&output.stdout)?)?;
  println!("Checked {packages} packages and {files} files for {TARGET}.");
  Ok(())
}

#[cfg(test)]
mod tests {
  use super::*;

  fn example(root: &Path) -> Result<Graph> {
    let mut packages = vec![];
    let mut nodes = vec![];
    let names = [
      "opendal-service-sftp",
      "russh",
      "russh-util",
      "ssh-cipher",
      "aes-gcm",
      "ring",
    ];
    for (index, name) in names.iter().enumerate() {
      let local = *name == "russh";
      let dir = root.join(if local { "vendor/russh" } else { name });
      fs::create_dir_all(&dir)?;
      let manifest_path = dir.join("Cargo.toml");
      fs::write(&manifest_path, "")?;
      packages.push(Package {
        id: name.to_string(),
        name: name.to_string(),
        version: "1".into(),
        source: (!local).then(|| CRATES_IO.to_owned()),
        manifest_path,
        targets: vec![],
      });
      let mut deps = vec![];
      if let Some(next) = names.get(index + 1) {
        let kind = (*next == "ring").then(|| "dev".to_owned());
        deps.push(Edge {
          pkg: next.to_string(),
          dep_kinds: vec![Dependency { kind }],
        });
      }
      nodes.push(Node {
        id: name.to_string(),
        deps,
      });
    }
    Ok(Graph {
      workspace_root: root.to_owned(),
      packages,
      resolve: Resolution { nodes },
    })
  }

  #[test]
  fn ignore_dev_only_edges_but_include_build_dependencies() -> Result<()> {
    let root = tempfile::tempdir()?;
    assert_eq!(check(example(root.path())?)?, (5, 5));
    let mut graph = example(root.path())?;
    graph.resolve.nodes[4].deps[0].dep_kinds.push(Dependency {
      kind: Some("build".into()),
    });
    assert!(check(graph).unwrap_err().to_string().contains("ring"));
    Ok(())
  }

  #[test]
  fn reject_a_substitute_transport_or_runtime() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut graph = example(root.path())?;
    graph.packages[1].manifest_path = root.path().join("other/Cargo.toml");
    assert!(
      check(graph)
        .unwrap_err()
        .to_string()
        .contains("vendor/russh")
    );
    let mut graph = example(root.path())?;
    graph.packages[2].source = None;
    assert!(check(graph).unwrap_err().to_string().contains("russh-util"));
    for name in ["nordisk-russh", "nordisk-russh-util"] {
      let mut graph = example(root.path())?;
      graph.packages[2].name = name.into();
      assert!(check(graph).unwrap_err().to_string().contains("SSH fork"));
    }
    Ok(())
  }

  #[test]
  fn reject_renamed_binaries_in_the_locked_sources() -> Result<()> {
    let root = tempfile::tempdir()?;
    let package = root.path().join("vendor/russh");
    for header in [
      &b"MZ\x90\0"[..],
      b"\x7fELF",
      b"!<arch>\n",
      b"\x64\x86\x03\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
    ] {
      let graph = example(root.path())?;
      fs::write(package.join("fixture.data"), header)?;
      let error = check(graph).unwrap_err();
      assert!(format!("{error:#}").contains("fixture.data"));
    }
    Ok(())
  }

  #[cfg(unix)]
  #[test]
  fn reject_a_link_at_the_reviewed_package_root() -> Result<()> {
    let root = tempfile::tempdir()?;
    let graph = example(root.path())?;
    let package = root.path().join("vendor/russh");
    let other = root.path().join("external");
    fs::rename(&package, &other)?;
    std::os::unix::fs::symlink(other, package)?;
    let error = check(graph).unwrap_err();
    assert!(format!("{error:#}").contains("vendor/russh"));
    Ok(())
  }

  #[test]
  fn check_provider_build_scripts_and_nested_object_files() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut graph = example(root.path())?;
    graph.packages[2].targets.push(Target {
      kind: vec!["custom-build".into()],
    });
    assert!(
      check(graph)
        .unwrap_err()
        .to_string()
        .contains("build script")
    );
    let nested = root.path().join("russh-util").join("objects");
    fs::create_dir(&nested)?;
    fs::write(nested.join("sample.OBJ"), [])?;
    let error = check(example(root.path())?).unwrap_err();
    assert!(format!("{error:#}").contains("sample.OBJ"));
    Ok(())
  }
}
