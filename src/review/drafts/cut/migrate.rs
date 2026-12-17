use super::*;
use crate::{
  library,
  review::{notes, tape::SourceTape},
};
use rustix::fs::{CWD, RenameFlags, renameat_with};
use std::{ffi::OsString, process::ExitCode};

#[derive(Default)]
struct Options {
  manifest: Option<PathBuf>,
  source: Option<PathBuf>,
  clips: Option<PathBuf>,
  output: Option<PathBuf>,
  full: bool,
  drafts: Vec<PathBuf>,
  earlier: Vec<PathBuf>,
  aliases: BTreeMap<String, String>,
}

pub(crate) fn cli(verify: bool, args: impl Iterator<Item = OsString>) -> ExitCode {
  match run(verify, args) {
    Ok(report) => {
      println!("{report}");
      ExitCode::SUCCESS
    }
    Err(error) => {
      eprintln!("{error:#}");
      ExitCode::FAILURE
    }
  }
}

fn run(verify: bool, mut args: impl Iterator<Item = OsString>) -> Result<Value> {
  let mut options = Options::default();
  while let Some(option) = args.next() {
    if option == "--full" {
      options.full = true;
      continue;
    }
    let value = args.next().context("Expected a value after each option")?;
    let path = std::path::absolute(Path::new(&value))?;
    match option.to_str() {
      Some("--project" | "--sequence") => options.manifest = Some(path),
      Some("--source-dir") => options.source = Some(path),
      Some("--clips-dir") if !verify => options.clips = Some(path),
      Some("--output") if !verify => options.output = Some(path),
      Some("--earlier") if !verify => options.earlier.push(path),
      Some("--draft") if !verify => options.drafts.push(path),
      Some("--merge") if !verify => {
        let (from, to) = value
          .to_str()
          .and_then(|v| v.split_once('='))
          .context("Use --merge alternate=sequence")?;
        ensure!(
          from != to && options.aliases.insert(from.into(), to.into()).is_none(),
          "Invalid merge"
        );
      }
      _ => bail!("Unknown migration or verification option"),
    }
  }
  if verify {
    let mut project =
      Project::load(&options.manifest.context("Specify --project")?).map_err(anyhow::Error::msg)?;
    ensure!(project.portable(), "Verify a .cut or .cutproj");
    if let Some(source) = options.source {
      project.source_dir = source;
    }
    return Ok(report(&verify_project(&project, options.full)?));
  }
  migrate(options)
}

fn report(book: &Book) -> Value {
  let files: BTreeMap<_, _> = book.files.iter().map(|(id, h)| (id, h.summary())).collect();
  json!({"sequences":files,"versions":book.saved.keys().collect::<Vec<_>>()})
}

fn verify_project(project: &Project, force: bool) -> Result<Book> {
  // The original JSON must never mask a missing frozen clip.
  let mut library = Library {
    clips: Vec::new(),
    errors: Vec::new(),
  };
  let book = Book::read(
    project,
    &mut library,
    if force { Check::Full } else { Check::Quick },
  )?;
  for snapshot in project.snapshots.values() {
    for (id, revision) in snapshot {
      book
        .files
        .get(id)
        .context("Unknown sequence in snapshot")?
        .info(*revision)?;
    }
  }
  Ok(book)
}

// Read a live edit.export response without asking the old app to create a
// saved version. Only registered score or mix files may satisfy the audio cue.
fn live_draft(input: &Path, project: &Project, clips: &[Clip]) -> Result<Edit> {
  #[derive(Deserialize)]
  struct Draft {
    sequence_id: String,
    base_version: Option<u64>,
    shots: Vec<Interval>,
    music: Option<Cue>,
    #[serde(default)]
    effects: crate::effects::Recipe,
  }
  #[derive(Deserialize)]
  struct Interval {
    shot_id: Option<String>,
    segment_id: String,
    start_ms: u64,
    end_ms: u64,
  }
  #[derive(Deserialize)]
  struct Cue {
    file_name: String,
    start_ms: i64,
    #[serde(default)]
    clip: crate::soundtrack::AudioClip,
    #[serde(default)]
    volume_keys: crate::soundtrack::VolumeCurve,
    level_percent: u8,
    enabled: bool,
    solo: bool,
  }
  let mut original: Value = serde_json::from_slice(&fs::read(input)?)?;
  let draft: Draft = serde_json::from_value(original.clone())?;
  // JSON transports may serialize 1.0 as 1. Normalize effect numbers to
  // the renderer's typed representation before comparing the handoff.
  if let Some(effects) = original.get_mut("effects") {
    *effects = serde_json::to_value(&draft.effects)?;
  }
  let seq = project
    .sequences
    .iter()
    .find(|s| s.sequence_id == draft.sequence_id)
    .context("Draft refers to an unknown sequence")?;
  let music = draft
    .music
    .map(|cue| -> Result<_> {
      let mut tracks = seq
        .music
        .iter()
        .chain(&seq.mix)
        .filter(|path| path.file_name().and_then(|s| s.to_str()) == Some(&cue.file_name));
      let path = tracks
        .next()
        .context("Draft needs a matching registered soundtrack")?
        .clone();
      ensure!(tracks.next().is_none(), "Draft track filename is ambiguous");
      Ok(crate::review::music::MusicSettings {
        path,
        start_ms: cue.start_ms,
        clip: cue.clip,
        volume_keys: cue.volume_keys,
        level: cue.level_percent,
        enabled: cue.enabled,
        solo: cue.solo,
      })
    })
    .transpose()?;
  let shots = draft
    .shots
    .into_iter()
    .map(|s| crate::project::Shot {
      shot_id: s.shot_id.unwrap_or_else(|| s.segment_id.clone()),
      clip_id: s.segment_id,
      start_ms: s.start_ms,
      end_ms: s.end_ms,
    })
    .collect();
  let mut edit = from_sequence(
    &Sequence {
      sequence_id: draft.sequence_id,
      shots,
      effects: draft.effects,
      ..Default::default()
    },
    clips,
  )?;
  edit.parent_version = draft.base_version;
  edit.music = music;
  let round_trip: Value =
    serde_json::from_str(&edit.clipboard_json().map_err(anyhow::Error::msg)?)?;
  ensure!(
    round_trip == original,
    "The reconstructed draft differs from edit.export"
  );
  Ok(edit)
}

fn from_sequence(seq: &Sequence, clips: &[Clip]) -> Result<Edit> {
  let resolved = seq.resolve(clips).map_err(anyhow::Error::msg)?;
  let mut tape = SourceTape::for_edit(
    clips,
    &resolved.indices,
    &resolved.trims,
    resolved.placements,
    resolved.effects,
  );
  tape.sequence_id = Some(seq.sequence_id.clone());
  Edit::capture(
    clips,
    &tape,
    tape.shots(),
    None,
    0,
    seq.soundtrack(!seq.effects.changes_time()),
    None,
  )
  .map_err(anyhow::Error::msg)
}

fn relative(root: &Path, path: &Path) -> PathBuf {
  let mut dir = root;
  let mut prefix = PathBuf::new();
  if let Ok(tail) = path.strip_prefix(dir) {
    return prefix.join(tail);
  }
  while let Some(parent) = dir.parent() {
    dir = parent;
    prefix.push("..");
    if let Ok(tail) = path.strip_prefix(dir) {
      return prefix.join(tail);
    }
  }
  path.to_owned()
}

fn library_project(root: PathBuf, source: PathBuf) -> Result<Project> {
  let first = store::versions(&root)?
    .first()
    .copied()
    .context("The library has no saved edits")?;
  let edit: Edit = store::read(&root, first)?;
  let name = root
    .file_name()
    .context("Choose a named clip folder")?
    .to_string_lossy()
    .into_owned();
  let seq = Sequence {
    sequence_id: "sequence".into(),
    name: name.clone(),
    shots: edit.project_shots(),
    music: edit.music.as_ref().map(|m| m.path.clone()),
    effects: edit.effects,
    ..Default::default()
  };
  Ok(Project {
    schema_version: 1,
    path: root.join("project.json"),
    name,
    clips_dir: root,
    source_dir: source,
    sequences: vec![seq],
    default_sequence_id: Some("sequence".into()),
    snapshots: Default::default(),
  })
}

fn migrate(opts: Options) -> Result<Value> {
  let output = opts
    .output
    .context("Specify a new directory with --output")?;
  ensure!(
    output.symlink_metadata().is_err(),
    "The migration destination already exists"
  );
  let standalone = opts.manifest.is_none();
  let project = if let Some(manifest) = opts.manifest {
    ensure!(
      opts.clips.is_none(),
      "Specify a manifest or a clip directory"
    );
    let mut p = Project::load(&manifest).map_err(anyhow::Error::msg)?;
    if let Some(source) = opts.source {
      p.source_dir = source;
    }
    p
  } else {
    library_project(
      opts.clips.context("Specify --clips-dir or --project")?,
      opts.source.context("Specify --source-dir")?,
    )?
  };
  ensure!(
    !project.portable() && !project.sequences.is_empty(),
    "Migrate a legacy project with at least one sequence"
  );
  let root = &project.clips_dir;
  let library = library::load(root)?;
  ensure!(
    library.errors.is_empty(),
    "Fix {} invalid library files first",
    library.errors.len()
  );
  let folder = root.join(".clip-review/edits");
  let _edits_lock = if folder.is_dir() {
    let f = fs::File::open(folder)?;
    f.try_lock()?;
    Some(f)
  } else {
    None
  };
  let ids = |s: &str| project.sequences.iter().any(|seq| seq.sequence_id == s);
  for (alt, main) in &opts.aliases {
    ensure!(
      alt != "main" && ids(alt) && ids(main) && !opts.aliases.contains_key(main),
      "Unknown or chained sequence merge"
    );
  }
  let mut previous = Vec::new();
  for path in opts.earlier {
    let old = Project::load_at(&path, project.path.parent()).map_err(anyhow::Error::msg)?;
    ensure!(
      !old.portable() && old.sequences.iter().all(|s| ids(&s.sequence_id)),
      "Unmatched earlier manifest"
    );
    previous.push(old);
  }
  let mut versions = BTreeMap::new();
  for v in store::versions(root)? {
    let mut edit: Edit = store::read(root, v).with_context(|| format!("Read v{v}"))?;
    if standalone && edit.sequence_id.is_none() {
      edit.sequence_id = Some("sequence".into())
    }
    ensure!(
      edit.sequence_id.as_deref().is_some_and(ids),
      "Unmatched v{v}. No versions have been migrated"
    );
    edit
      .resolve(&library.clips)
      .map_err(anyhow::Error::msg)
      .with_context(|| format!("Validate v{v}"))?;
    versions.insert(v, edit);
  }
  let mut live = BTreeMap::new();
  for path in opts.drafts {
    let edit = live_draft(&path, &project, &library.clips)?;
    let id = edit.sequence_id.clone().context("Unnamed draft")?;
    ensure!(
      live.insert(id, edit).is_none(),
      "Duplicate draft for sequence"
    );
  }
  let notes = notes::store::load::<Value>(root)?
    .into_iter()
    .map(|(id, entry)| Ok((id, entry?)))
    .collect::<Result<Vec<_>>>()?;
  let staging = tempfile::Builder::new()
    .prefix(".migrate-")
    .tempdir_in(output.parent().context("Invalid output folder")?)?;
  let mut manifest = project.clone();
  manifest.schema_version = 2;
  manifest.sequences.clear();
  manifest.clips_dir = relative(&output, root);
  manifest.source_dir = relative(&output, &project.source_dir);
  if let Some(id) = manifest.default_sequence_id.as_mut()
    && let Some(merged) = opts.aliases.get(id)
  {
    *id = merged.clone()
  }
  let mut imported = 0;
  let mut heads = BTreeMap::new();
  for (index, seq) in project.sequences.iter().enumerate() {
    let id = &seq.sequence_id;
    if opts.aliases.contains_key(id) {
      continue;
    }
    let file = if id.len() < 100
      && id
        .bytes()
        .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
    {
      format!("{id}.cut")
    } else {
      format!("sequence-{}.cut", index + 1)
    };
    let path = staging.path().join(&file);
    fs::File::create_new(&path)?;
    let mut db = Connection::open(&path)?;
    db.execute_batch(include_str!("schema.sql"))?;
    db.execute_batch("PRAGMA foreign_keys=ON;")?;
    let tx = db.transaction()?;
    let asset = |p: &PathBuf| resources::embed(&tx, root, p, "music");
    let music = seq.music.as_ref().map(asset).transpose()?;
    let mix = seq.mix.as_ref().map(asset).transpose()?;
    let mut refs = BTreeMap::new();
    let mut number = 0;
    let mut branch_heads = BTreeMap::new();
    let mut active = "main".to_owned();
    let mut newest = 0;
    let mut insert = |edit: &Edit, mut entry: Revision| -> Result<u64> {
      let mut local = edit.clone();
      local.sequence_id = Some(id.clone());
      let data = resources::freeze(&tx, root, &project.source_dir, &library.clips, &local)?;
      number += 1;
      entry.revision = number;
      entry.insert(&tx, &data)?;
      Ok(number)
    };
    let legacy = |branch: &str, op: &str| Revision {
      revision: 0,
      parent: None,
      copied_from: None,
      branch: branch.into(),
      actor: "legacy".into(),
      operation: op.into(),
      created_ms: None,
      version: None,
    };
    for s in std::iter::once(seq).chain(
      project
        .sequences
        .iter()
        .filter(|s| opts.aliases.get(&s.sequence_id) == Some(id)),
    ) {
      let branch = if s.sequence_id == *id {
        "main"
      } else {
        &s.sequence_id
      };
      let base = from_sequence(s, &library.clips)?;
      let base_rev = insert(&base, legacy(branch, "base"))?;
      branch_heads.insert(branch.to_owned(), base_rev);
      for (i, p) in previous.iter().enumerate() {
        if let Some(old) = p.sequences.iter().find(|o| o.sequence_id == s.sequence_id) {
          let rev = insert(
            &from_sequence(old, &library.clips)?,
            legacy(branch, "earlier manifest"),
          )?;
          manifest
            .snapshots
            .entry(format!("Original {}", i + 1))
            .or_default()
            .insert(id.clone(), rev);
        }
      }
    }
    for (&version, edit) in &versions {
      let name = edit.sequence_id.as_ref().unwrap();
      if name != id && opts.aliases.get(name) != Some(id) {
        continue;
      }
      let branch = if name == id { "main" } else { name };
      let mut revision = legacy(branch, "save");
      revision.parent = edit
        .parent_version
        .map(|v| {
          refs
            .get(&v)
            .copied()
            .with_context(|| format!("Missing or unrelated parent v{v} for v{version}"))
        })
        .transpose()?;
      revision.version = Some(version);
      let rev = insert(edit, revision)?;
      refs.insert(version, rev);
      branch_heads.insert(branch.to_owned(), rev);
      if version > newest {
        active = branch.to_owned();
        newest = version
      }
      imported += 1;
    }
    for (branch, rev) in &branch_heads {
      let key = if branch == "main" { id } else { branch };
      let head = if let Some(edit) = live.remove(key) {
        let mut entry = legacy(branch, "import draft");
        entry.parent = Some(if let Some(version) = edit.parent_version {
          *refs.get(&version).context("Unknown draft base version")?
        } else {
          *rev
        });
        ensure!(
          entry.parent == Some(*rev),
          "Draft is based on a different saved version"
        );
        active = branch.clone();
        insert(&edit, entry)?
      } else {
        *rev
      };
      tx.execute("INSERT INTO branches VALUES(?,?,?)", (branch, head, rev))?;
    }
    let head = branch_heads[&active];
    heads.insert(id.clone(), head);
    tx.execute(
      "INSERT INTO document VALUES(?,?,?,?,?)",
      (id, &seq.name, &active, music, mix),
    )?;
    for (key, original) in &notes {
      let mut note = original.clone();
      let anchor = &mut note["anchor"];
      let version = anchor["scope"]["version"].as_u64();
      let sequence = anchor["sequence_id"]
        .as_str()
        .or_else(|| version.and_then(|v| versions.get(&v)?.sequence_id.as_deref()));
      if !sequence.is_some_and(|s| s == id || opts.aliases.get(s) == Some(id)) {
        continue;
      }
      anchor["sequence_id"] = json!(id);
      tx.execute(
        "INSERT INTO annotations(id,revision,actor,body) VALUES(?,?,'legacy',?)",
        (key, version.and_then(|v| refs.get(&v)), note.to_string()),
      )?;
    }
    if opts.full {
      resources::register_full(&tx, root, &project.source_dir)?;
    }
    tx.commit()?;
    db.close().map_err(|(_, e)| e)?;
    fs::File::open(path)?.sync_all()?;
    let mut dst = seq.clone();
    dst.file = file.into();
    dst.music = None;
    dst.mix = None;
    let export = if active == "main" {
      seq
    } else {
      project
        .sequences
        .iter()
        .find(|s| s.sequence_id == active)
        .context("Missing alternate")?
    };
    dst.export = export.export.as_ref().map(|p| relative(&output, p));
    manifest.sequences.push(dst);
  }
  ensure!(
    imported == versions.len() && live.is_empty(),
    "Missing saved revisions or drafts"
  );
  manifest.snapshots.insert("Imported".into(), heads);
  let target = staging.path().join("project.cutproj");
  fs::write(&target, serde_json::to_vec_pretty(&manifest)?)?;
  fs::File::open(&target)?.sync_all()?;
  let migrated = Project::load(&target).map_err(anyhow::Error::msg)?;
  let book = verify_project(&migrated, false)?;
  for (v, before) in &mut versions {
    let after = &book.saved[v].edit;
    if let Some(id) = &before.sequence_id
      && let Some(merged) = opts.aliases.get(id)
    {
      before.sequence_id = Some(merged.clone());
    }
    if let (Some(a), Some(b)) = (&mut before.music, &after.music) {
      ensure!(
        resources::fingerprint(root, &a.path, false)?
          == resources::fingerprint(root, &b.path, false)?,
        "Audio mismatch at v{v}"
      );
      a.path = b.path.clone();
    }
    ensure!(before == after, "Playback mismatch at v{v}");
  }
  ensure!(
    store::versions(root)? == versions.keys().copied().collect::<Vec<_>>(),
    "Versions changed during migration"
  );
  fs::File::open(staging.path())?.sync_all()?;
  renameat_with(CWD, staging.path(), CWD, &output, RenameFlags::NOREPLACE)?;
  Ok(report(&book))
}
