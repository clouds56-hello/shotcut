use super::*;
use crate::review::tape::SourceTape;
use gpui::{AppContext, Context};

#[derive(Deserialize, Clone)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Action {
  Verify {
    #[serde(default)]
    mode: Mode,
  },
  List {},
  Outputs {
    before_id: Option<u64>,
    limit: Option<usize>,
    output_id: Option<u64>,
  },
  PreviewOutput {
    output_id: u64,
  },
  CompareOutput {
    output_id: u64,
  },
  Get {
    revision: u64,
  },
  Diff {
    revision: u64,
    from_revision: Option<u64>,
  },
  Preview {
    revision: u64,
  },
  Resume {},
  Branch {
    name: String,
    revision: Option<u64>,
  },
  Checkout {
    name: String,
  },
  Restore {
    revision: u64,
  },
  Discard {},
  Panel {
    open: bool,
  },
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Mode {
  #[default]
  Quick,
  Full,
}

pub(super) fn read_edit(
  path: &Path,
  root: &Path,
  revision: u64,
  numbers: &Numbers,
) -> Result<Edit> {
  let mut edit = resources::thaw(&open(path, false)?, root, revision)?;
  edit.parent_version = edit.parent_version.map(|v| numbers.display(v));
  Ok(edit)
}

struct Change<'a> {
  actor: &'a str,
  operation: &'a str,
  version: Option<u64>,
  from: Option<u64>,
  preview: Option<u64>,
}

impl History {
  fn append(
    &mut self,
    project: &Project,
    clips: &[Clip],
    edit: &Edit,
    change: Change<'_>,
  ) -> Result<()> {
    let mut db = open(&self.path, true)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    self.check(&tx)?;
    let active = self.active();
    let parent = change.preview.unwrap_or(active.head);
    self.info(parent)?;
    let revision = self.revisions.last().context("Empty document")?.revision + 1;
    // Editing an older revision implicitly forks, preserving the old head.
    let fork = active.fork_from(change.preview).is_some();
    let branch = if fork {
      format!("edit-{revision}")
    } else {
      self.branch.clone()
    };
    let row = Revision {
      revision,
      parent: Some(parent),
      copied_from: change.from,
      branch: branch.clone(),
      actor: change.actor.into(),
      operation: change.operation.into(),
      created_ms: Some(now()),
      version: change.version,
    };
    let mut stored = edit.clone();
    stored.parent_version = edit.parent_version.map(|v| self.numbers.local(v));
    stored.resume = super::super::Cursor::Playhead { tape_ms: 0 };
    let body = resources::freeze(&tx, &project.clips_dir, &project.source_dir, clips, &stored)?;
    row.insert(&tx, &body)?;
    let checkpoint = if change.version.is_some() || change.operation == "discard" {
      revision
    } else if fork {
      parent
    } else {
      active.checkpoint
    };
    if fork {
      tx.execute(
        "INSERT INTO branches VALUES(?,?,?)",
        (&branch, revision, checkpoint),
      )?;
      tx.execute("UPDATE document SET current_branch=?", [&branch])?;
    } else {
      tx.execute(
        "UPDATE branches SET head=?,checkpoint=? WHERE name=?",
        (revision, checkpoint, &branch),
      )?;
    }
    let total: usize = tx.query_row("SELECT count(*) FROM sources", [], |r| r.get(0))?;
    tx.commit()?;
    self.current = edit.clone();
    if self.verification["total"].as_u64() != Some(total as u64)
      && self.verification["status"] != "running"
    {
      self.verification = json!({"status":"changed","total":total});
    }
    self.branch = branch.clone();
    self.branches.insert(
      branch,
      Ref {
        head: revision,
        checkpoint,
      },
    );
    self.revisions.push(row);
    Ok(())
  }

  fn select(&mut self, root: &Path, clips: &[Clip], name: &str, create: Option<u64>) -> Result<()> {
    ensure!(
      !name.trim().is_empty()
        && name.len() <= 80
        && name == name.trim()
        && !name.chars().any(char::is_control),
      "Use a short branch name"
    );
    let reference = if let Some(rev) = create {
      self.info(rev)?;
      ensure!(!self.branches.contains_key(name), "Branch already exists");
      Ref {
        head: rev,
        checkpoint: rev,
      }
    } else {
      *self.branches.get(name).context("Unknown branch")?
    };
    let mut db = open(&self.path, true)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    self.check(&tx)?;
    let mut edit = resources::thaw(&tx, root, reference.head)?;
    edit.parent_version = edit.parent_version.map(|v| self.numbers.display(v));
    edit.resolve(clips).map_err(anyhow::Error::msg)?;
    if create.is_some() {
      tx.execute(
        "INSERT INTO branches VALUES(?,?,?)",
        (name, reference.head, reference.checkpoint),
      )?;
    }
    tx.execute("UPDATE document SET current_branch=?", [name])?;
    tx.commit()?;
    self.current = edit;
    self.branch = name.into();
    self.branches.insert(name.into(), reference);
    Ok(())
  }

  pub(super) fn read(&self, root: &Path, revision: u64) -> Result<Edit> {
    self.info(revision)?;
    read_edit(&self.path, root, revision, &self.numbers)
  }

  fn list(&self) -> Result<Value> {
    let db = open(&self.path, false)?;
    let mut renders = Vec::new();
    let mut query =
      db.prepare("SELECT revision,created_ms,actor,body,id FROM renders ORDER BY id")?;
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
      let body: Value = serde_json::from_str(&row.get::<_, String>(3)?)?;
      renders.push(json!({
        "revision":row.get::<_,u64>(0)?,"created_ms":row.get::<_,u64>(1)?,
        "actor":row.get::<_,String>(2)?,"render":body,"output_id":row.get::<_,u64>(4)?
      }));
    }
    let annotations = db
      .prepare("SELECT id,revision,actor FROM annotations ORDER BY event")?
      .query_map([], |r| {
        Ok(json!({
          "id":r.get::<_,String>(0)?,"revision":r.get::<_,Option<u64>>(1)?,
          "actor":r.get::<_,String>(2)?
        }))
      })?
      .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut revisions = serde_json::to_value(&self.revisions)?;
    for row in revisions.as_array_mut().unwrap() {
      if let Some(v) = row["version"].as_u64() {
        row["document_version"] = json!(self.numbers.local(v));
      }
    }
    Ok(
      json!({"sequence_id":self.current.sequence_id,"current":self.summary(),"branches":self.branches,"revisions":revisions,"renders":renders,"annotations":annotations}),
    )
  }
}

impl SourceTape {
  fn finish_revision(&mut self) {
    self.changed_cut = false;
    self.historical = None;
    self.preview_return = None;
    self.output_comparison = None;
  }
}

impl Review {
  pub(in crate::review) fn check_revision(
    &self,
    id: Option<&str>,
    expected: &Value,
  ) -> Result<(), String> {
    let history = id
      .and_then(|id| self.drafts.book.files.get(id))
      .ok_or("Choose a sequence with embedded history.")?;
    if Some(history.active().head) == expected.as_u64() {
      Ok(())
    } else {
      Err("Sequence revision changed. Read history before retrying.".into())
    }
  }

  pub(in crate::review) fn resume_history(
    &mut self,
    id: &str,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self
      .history_action(id, Action::Resume {}, cx)
      .map(|_| ())
      .map_err(|err| err.to_string())
  }

  pub(in crate::review) fn agent_revisions(
    &mut self,
    mut command: Value,
    cx: &mut Context<Self>,
  ) -> Result<Value, String> {
    let fields = command
      .as_object_mut()
      .ok_or("Expected a history request.")?;
    fields.remove("op");
    let id = fields
      .remove("sequence_id")
      .and_then(|v| v.as_str().map(str::to_owned))
      .ok_or("Specify sequence_id.")?;
    let action: Action =
      serde_json::from_value(command).map_err(|_| "Invalid history action or fields.")?;
    self
      .history_action(&id, action, cx)
      .map_err(|e| e.to_string())
  }

  pub(super) fn history_action(
    &mut self,
    id: &str,
    action: Action,
    cx: &mut Context<Self>,
  ) -> Result<Value> {
    self.checked_history_action(id, action, cx, |_| Ok(()))
  }

  pub(in crate::review) fn preview_checked(
    &mut self,
    id: &str,
    revision: u64,
    cx: &mut Context<Self>,
    verify: impl FnOnce(&SourceTape) -> Result<(), String>,
  ) -> Result<Value, String> {
    self
      .checked_history_action(id, Action::Preview { revision }, cx, |tape| {
        verify(tape).map_err(anyhow::Error::msg)
      })
      .map_err(|err| err.to_string())
  }

  fn checked_history_action(
    &mut self,
    id: &str,
    action: Action,
    cx: &mut Context<Self>,
    verify: impl FnOnce(&SourceTape) -> Result<()>,
  ) -> Result<Value> {
    match action {
      Action::PreviewOutput { output_id } => return self.preview_output(id, output_id, false, cx),
      Action::CompareOutput { output_id } => return self.preview_output(id, output_id, true, cx),
      _ => {}
    }
    let p = self.project.as_ref().context("Open a project")?;
    let actor = self.drafts.book.actor();
    let book = &mut self.drafts.book;
    let h = book
      .files
      .get_mut(id)
      .context("Unknown sequence or legacy project")?;
    let parked = self.tape.sequence_id.as_deref() != Some(id);
    let preview = if parked {
      self.tabs.get(id).and_then(|t| t.tape.historical)
    } else {
      self.tape.historical
    };
    match action {
      Action::List {} => return h.list(),
      Action::Outputs {
        before_id,
        limit,
        output_id,
      } => {
        return h.output_page(&p.clips_dir, id, before_id, limit, output_id);
      }
      Action::Diff {
        revision,
        from_revision,
      } => {
        return h.diff(id, revision, from_revision);
      }
      Action::Verify { mode } => {
        ensure!(
          h.verification["status"] != "running",
          "Verification is already running"
        );
        let file = h.path.clone();
        let source = p.source_dir.clone();
        let root = p.clips_dir.clone();
        let name = id.to_owned();
        let expected = h.revisions.len();
        let full = matches!(mode, Mode::Full);
        let check = if full { Check::Full } else { Check::Quick };
        let label = if full { "full" } else { "quick" };
        let task = cx.background_spawn(async move {
          let verify = || -> Result<Value> {
            let db = open(&file, false)?;
            let (files, bytes, hashes) =
              resources::match_sources(&db, &root, &source, check, &mut HashMap::new())?;
            Ok(json!({
              "mode":label,"matched":files,"total":files,
              "bytes_read":bytes,"full_hashes":hashes,"status":"verified"
            }))
          };
          verify().unwrap_or_else(|e| {
            json!({
              "mode":label,"status":"failed","error":e.to_string()
            })
          })
        });
        h.verification = json!({"status":"running","mode":label});
        cx.spawn(async move |view, cx| {
          let result = task.await;
          let _ = view.update(cx, |view, cx| {
            if let Some(h) = view.drafts.book.files.get_mut(&name)
              && h.verification["status"] == "running"
            {
              h.verification = if h.revisions.len() == expected {
                result
              } else {
                json!({"status":"changed"})
              };
              cx.notify();
            }
          });
        })
        .detach();
        cx.notify();
        return Ok(h.verification.clone());
      }
      Action::Get { revision } => {
        let edit = h.read(&p.clips_dir, revision)?;
        let data: Value =
          serde_json::from_str(&edit.clipboard_json().map_err(anyhow::Error::msg)?)?;
        return Ok(json!({"change":h.info(revision)?,"edit":data}));
      }
      Action::Panel { open } => {
        if open && !parked {
          h.outputs = None;
          h.details = None;
        }
        book.panel = open;
        cx.notify();
        return Ok(json!({"open":open}));
      }
      _ => (),
    }
    ensure!(
      !self.loading
        && self.versions.is_none()
        && self.drafts.pending.is_none()
        && self.drafts.preparing.is_none()
        && !self.notes.composing()
        && !self.notes.saving(),
      "Finish the pending operation first"
    );
    let busy = if parked {
      self
        .tabs
        .get(id)
        .is_some_and(|tab| tab.music.loading() || tab.comparison.adjusted())
    } else {
      self.music.loading()
        || self.comparison.adjusted()
        || self.comparison.playing()
        || self.tape.dragging()
        || self.scrub.is_some()
    };
    ensure!(
      !busy && !book.pending.contains_key(id),
      "Finish the pending music or cut adjustment first"
    );
    if matches!(action, Action::Resume {}) {
      // A repeated request can follow a click or another client's return.
      // Reloading an already active head loses the tab's undo and redo stacks.
      if preview.is_none() && (!parked || self.tabs.contains_key(id)) {
        return Ok(
          json!({"sequence_id":id,"current":h.summary(),"preview":null,"background":parked}),
        );
      }
      let saved = if parked {
        self
          .tabs
          .get_mut(id)
          .and_then(|tab| tab.tape.preview_return.take())
      } else {
        self.tape.preview_return.take()
      };
      if let Some(tab) = saved {
        h.details = None;
        if let Some(panel) = &mut h.outputs {
          panel.selected = None;
        }
        let summary = h.summary();
        if parked {
          self.tabs.insert(id.into(), *tab);
        } else {
          self.show_tab(*tab, cx);
        }
        cx.notify();
        return Ok(json!({"sequence_id":id,"current":summary,"preview":null,"background":parked}));
      }
    }
    let clips = &self.library.clips;
    let mut detached = None;
    match action {
      Action::Branch { name, revision } => h.select(
        &p.clips_dir,
        clips,
        &name,
        Some(revision.or(preview).unwrap_or(h.active().head)),
      )?,
      Action::Checkout { name } => h.select(&p.clips_dir, clips, &name, None)?,
      Action::Restore { .. } | Action::Discard {} => {
        let discard = matches!(action, Action::Discard {});
        let rev = if let Action::Restore { revision } = action {
          revision
        } else {
          h.active().checkpoint
        };
        let mut edit = h.read(&p.clips_dir, rev)?;
        edit.parent_version = h.version(h.active().checkpoint);
        if !discard || h.dirty() {
          h.append(
            p,
            clips,
            &edit,
            Change {
              actor,
              operation: if discard { "discard" } else { "restore" },
              version: None,
              from: Some(rev),
              preview: None,
            },
          )?;
        }
      }
      Action::Preview { revision } => detached = Some(revision),
      Action::Resume {} => (),
      _ => unreachable!(),
    }
    let edit = if let Some(rev) = detached {
      h.read(&p.clips_dir, rev)?
    } else {
      h.current.clone()
    };
    let version = h.version(detached.unwrap_or(h.active().checkpoint));
    let dirty = detached.is_none() && h.dirty();
    let summary = h.summary();
    let resolved = edit.resolve(clips).map_err(anyhow::Error::msg)?;
    let tape = SourceTape::for_sequence(id, clips, resolved);
    verify(&tape)?;
    if let Some(panel) = &mut h.outputs {
      panel.selected = None;
    }
    // Resolve before detaching the working cut. A failed lookup must leave
    // the playhead, undo stack and any earlier return point untouched.
    let browsing_history = !parked
      && self.studio.section == crate::review::studio::Section::History
      && !self.tape.layers.open;
    let resume = if detached.is_none() {
      None
    } else if preview.is_some() {
      self
        .edit_tape_mut(parked.then_some(id))
        .1
        .preview_return
        .take()
    } else if parked {
      self.tabs.remove(id).map(Box::new)
    } else {
      Some(Box::new(self.take_active_tab()))
    };
    if let Some(saved) = &resume {
      self.sequence_bookmarks.insert(id.into(), saved.bookmark);
    }
    self.install_tape(id, tape, edit.music, version, parked, cx);
    let (_, tape) = self.edit_tape_mut(parked.then_some(id));
    tape.historical = detached;
    tape.preview_return = resume;
    tape.preview_layer_changes();
    if browsing_history && detached.is_some() {
      tape.layers.open = false;
    }
    if dirty {
      tape.mark_new_sequence();
    }
    if detached.is_some() && tape.preview_return.is_none() {
      self.prepare_review_head(id, cx);
    }
    self.refresh_library_uses(cx);
    cx.notify();
    Ok(json!({"sequence_id":id,"current":summary,"preview":detached,"background":parked}))
  }

  pub(in crate::review) fn discard_history(&mut self, cx: &mut Context<Self>) -> bool {
    if let Some(id) = self.tape.sequence_id.clone()
      && self.drafts.book.dirty(&id)
      && self.tape.historical.is_none()
    {
      let result = (|| -> Result<()> {
        let actor = self.drafts.book.actor();
        let h = self.drafts.book.files.get_mut(&id).unwrap();
        let checkpoint = h.active().checkpoint;
        let edit = h.read(&self.clips_dir, checkpoint)?;
        h.append(
          self.project.as_ref().unwrap(),
          &self.library.clips,
          &edit,
          Change {
            actor,
            operation: "discard",
            version: None,
            from: Some(checkpoint),
            preview: None,
          },
        )
      })();
      if let Err(error) = result {
        self.drafts.error = Some(error.to_string());
        cx.notify();
        return false;
      }
    }
    true
  }

  pub(in crate::review) fn save_document(&mut self, edit: &Edit) -> Result<u64> {
    let id = edit
      .sequence_id
      .as_deref()
      .context("Choose a named sequence to save")?;
    let version = self
      .drafts
      .versions
      .last()
      .copied()
      .unwrap_or_default()
      .checked_add(1)
      .context("No more versions available")?;
    let parked = self.tabs.contains_key(id).then_some(id);
    let preview = self.edit_view(parked).tape.historical;
    let actor = self.drafts.book.actor();
    let history = self
      .drafts
      .book
      .files
      .get_mut(id)
      .context("Unknown sequence")?;
    history.append(
      self.project.as_ref().unwrap(),
      &self.library.clips,
      edit,
      Change {
        actor,
        operation: "save",
        version: Some(version),
        from: None,
        preview,
      },
    )?;
    let revision = history.active().head;
    self.drafts.book.saved.insert(
      version,
      SavedEdit {
        revision,
        edit: edit.clone(),
      },
    );
    let (_, tape) = self.edit_tape_mut(parked);
    tape.finish_revision();
    Ok(version)
  }

  // A viewer seek, note, selection or tab change never creates a revision.
  // Record only applied decisions. For a pending soundtrack replacement the
  // request follows its tab until the audio decoder has accepted the file.
  pub(in crate::review) fn record_cut(&mut self, id: &str, agent_op: Option<&str>) -> Result<bool> {
    if !self.drafts.book.contains(id) || self.drafts.saving_tab(id) {
      return Ok(false);
    }
    let parked = if self.tabs.contains_key(id) {
      Some(id)
    } else if !self.comparing_versions() && self.tape.sequence_id.as_deref() == Some(id) {
      None
    } else {
      return Ok(false);
    };
    let target = self.edit_view(parked);
    let h = &self.drafts.book.files[id];
    if target.music.loading() {
      if let Some(op) = agent_op
        && (target.tape.changed_cut
          || op.starts_with("music")
          || matches!(op, "project.replace" | "undo" | "redo"))
      {
        self.drafts.book.pending.insert(id.into(), op.into());
      }
      return Ok(false);
    }
    let Ok(music) = target.music.settings() else {
      self.drafts.book.pending.remove(id);
      return Ok(false);
    };
    let preview = target.tape.historical;
    let original = if preview.is_some() {
      &target.tape.baseline_music
    } else {
      &h.current.music
    };
    let changed = target.tape.changed_cut;
    if !changed && music == *original {
      self.drafts.book.pending.remove(id);
      return Ok(false);
    }
    let version = h.version(preview.unwrap_or(h.active().checkpoint));
    let edit = Edit::capture(
      &self.library.clips,
      target.tape,
      target.tape.shots(),
      None,
      0,
      music,
      version,
    )
    .map_err(anyhow::Error::msg)?;
    let op = self
      .drafts
      .book
      .pending
      .get(id)
      .map(String::as_str)
      .or(agent_op);
    let history = self.drafts.book.files.get_mut(id).unwrap();
    let different = preview.is_some() || !edit.same_cut(&history.current);
    if different {
      let operation = op.unwrap_or(if changed { "edit" } else { "music" });
      history.append(
        self.project.as_ref().unwrap(),
        &self.library.clips,
        &edit,
        Change {
          actor: if op.is_some() { "agent" } else { "human" },
          operation,
          version: None,
          from: None,
          preview,
        },
      )?;
    }
    self.drafts.book.pending.remove(id);
    let (_, tape) = self.edit_tape_mut(parked);
    tape.finish_revision();
    Ok(different)
  }

  pub(in crate::review) fn flush_history(&mut self, cx: &mut Context<Self>) {
    if self.drafts.book.files.is_empty() || self.drafts.busy() || self.loading {
      return;
    }
    // Paired pictures are immutable. A parked working tab with the same ID
    // can still receive agent edits or finish loading a replacement track.
    let active = self
      .tape
      .sequence_id
      .as_ref()
      .filter(|_| !self.comparing_versions());
    let ids: Vec<_> = self.tabs.keys().chain(active).cloned().collect();
    for id in ids {
      // A preview must not consume the working tab's pending music edit.
      // Its decoder will publish the change with the original actor.
      if self.reviewing_revision(&id)
        && self.parked_head(&id).is_some_and(|tab| tab.music.loading())
      {
        continue;
      }
      match self.record_cut(&id, None) {
        Ok(true) => cx.notify(),
        Ok(false) => (),
        Err(e) => {
          let message = format!("Could not record draft. {e}");
          if self.drafts.error.as_ref() != Some(&message) {
            self.drafts.error = Some(message);
            cx.notify();
          }
        }
      }
    }
  }
}
