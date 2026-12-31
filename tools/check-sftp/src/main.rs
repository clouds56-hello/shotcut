//! Inspect the locked Windows SFTP sources before building the editor.
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{
  collections::{HashMap, HashSet},
  fs,
  path::{Path, PathBuf},
  process::Command,
};

const TARGET: &str = "x86_64-pc-windows-msvc";
const PROVIDERS: [&str; 3] = ["russh", "nordisk-russh", "nordisk-russh-util"];

#[derive(Deserialize)]
struct Graph {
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

fn inspect(root: &Path) -> Result<usize> {
  let mut files = 0;
  for entry in fs::read_dir(root)? {
    let entry = entry?;
    let path = entry.path();
    let kind = entry.file_type()?;
    ensure!(!kind.is_symlink(), "Check source link {}", path.display());
    if kind.is_dir() {
      files += inspect(&path)?;
      continue;
    }
    let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
    let extension = name.rsplit_once('.').map(|(_, ext)| ext).unwrap_or("");
    ensure!(
      !matches!(
        extension,
        "o" | "obj" | "a" | "lib" | "exe" | "dll" | "so" | "dylib" | "pyd" | "rlib" | "wasm"
      ) && !name.contains(".so."),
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
    if PROVIDERS.contains(&name) {
      ensure!(
        name != "russh" || package.source.is_none(),
        "Expected the workspace SSH provider"
      );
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
      "nordisk-russh",
      "nordisk-russh-util",
      "ring",
    ];
    for (index, name) in names.iter().enumerate() {
      let dir = root.join(name);
      fs::create_dir_all(&dir)?;
      let manifest_path = dir.join("Cargo.toml");
      fs::write(&manifest_path, "")?;
      packages.push(Package {
        id: name.to_string(),
        name: name.to_string(),
        version: "1".into(),
        source: None,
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
      packages,
      resolve: Resolution { nodes },
    })
  }

  #[test]
  fn ignore_dev_only_edges_but_include_build_dependencies() -> Result<()> {
    let root = tempfile::tempdir()?;
    assert_eq!(check(example(root.path())?)?, (4, 4));
    let mut graph = example(root.path())?;
    graph.resolve.nodes[3].deps[0].dep_kinds.push(Dependency {
      kind: Some("build".into()),
    });
    assert!(check(graph).unwrap_err().to_string().contains("ring"));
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
    let nested = root.path().join("nordisk-russh-util").join("objects");
    fs::create_dir(&nested)?;
    fs::write(nested.join("sample.OBJ"), [])?;
    let error = check(example(root.path())?).unwrap_err();
    assert!(format!("{error:#}").contains("sample.OBJ"));
    Ok(())
  }
}
