//! A comparison can be opened on top of a revision preview. Return one level
//! at a time, using the actual parked tab rather than the visible playhead.
use super::{Review, Value, json};
use crate::{
  library::format_time,
  review::{ACCENT, control, resume::Bookmark, studio},
};

pub(in crate::review) struct ReturnTarget<'a> {
  sequence_id: &'a str,
  name: &'a str,
  revision: Option<u64>,
  version: Option<u64>,
  preview: bool,
  draft: bool,
  bookmark: Option<Bookmark>,
  from_preview: Option<u64>,
}

fn identity(revision: Option<u64>, version: Option<u64>) -> String {
  match (revision, version) {
    (Some(r), Some(v)) => format!("r{r} · v{v}"),
    (Some(r), None) => format!("r{r}"),
    (None, Some(v)) => format!("v{v}"),
    (None, None) => String::new(),
  }
}

impl ReturnTarget<'_> {
  pub(in crate::review) fn destination(&self) -> String {
    let mut label = if self.preview {
      "preview"
    } else if self.draft {
      "working draft"
    } else {
      "working cut"
    }
    .to_owned();
    let suffix = identity(self.revision, self.version);
    if !suffix.is_empty() {
      label.push_str(" · ");
      label.push_str(&suffix);
    }
    label
  }

  pub(in crate::review) fn tip(&self) -> String {
    let shortcut = if self.from_preview.is_some() {
      "Esc"
    } else {
      "Esc or ⇧V"
    };
    let mut tip = format!(
      "Return to {}    {shortcut}\n{}",
      self.destination(),
      self.name
    );
    if let Some(mark) = self.bookmark {
      tip.push_str(&format!(
        " · {} · {}",
        format_time(mark.position),
        studio::monitor_label(mark.monitor)
      ));
    }
    tip
  }

  pub(super) fn button_label(&self) -> String {
    let prefix = if self.draft { "Draft " } else { "" };
    self
      .revision
      .map_or_else(|| "Edit".into(), |r| format!("{prefix}r{r}"))
  }

  // The command can be copied directly from state. Include both ends so a
  // delayed return cannot exit a different comparison or close a working cut.
  pub(in crate::review) fn request(&self, editor: &Review) -> Value {
    let guard = control::fingerprint(&(
      self.sequence_id,
      self.from_preview,
      editor.comparison_return_key(),
      self.preview,
      self.revision,
      self.version,
      self.draft,
      self.bookmark,
    ));
    if self.from_preview.is_some() {
      json!({"op":"history","action":"resume","sequence_id":self.sequence_id,"if_return_target":guard})
    } else {
      json!({"op":"edit","action":"return","if_return_target":guard})
    }
  }

  pub(in crate::review) fn state(&self, editor: &Review) -> Value {
    json!({
      "kind": if self.preview { "preview" } else { "working" },
      "sequence_id": self.sequence_id, "name": self.name,
      "revision": self.revision, "version": self.version, "draft": self.draft,
      "tape_ms": self.bookmark.map(|m| m.position),
      "monitor": self.bookmark.map(|m| m.monitor),
      "request": self.request(editor),
    })
  }
}

impl Review {
  pub(in crate::review) fn return_target(&self) -> Option<ReturnTarget<'_>> {
    self.preview.as_ref()?;
    let (id, preview, mark, from_preview) = if self.comparing_versions() {
      let id = self.comparison_origin()?;
      let tab = self.tabs.get(id)?;
      (id, tab.tape.historical, Some(tab.bookmark), None)
    } else {
      let from = self.tape.historical?;
      let id = self.tape.sequence_id.as_deref()?;
      let mark = self
        .tape
        .preview_return
        .as_ref()
        .map(|t| t.bookmark)
        .or_else(|| self.sequence_bookmarks.get(id).copied());
      (id, None, mark, Some(from))
    };
    let displayed = self.drafts.book.displayed(id, preview);
    let draft = preview.is_none() && self.has_draft(id);
    let version = displayed.map_or_else(
      || {
        self
          .tabs
          .get(id)
          .filter(|_| !draft)
          .and_then(|tab| tab.version)
      },
      |d| d.version,
    );
    Some(ReturnTarget {
      sequence_id: id,
      name: self.sequence(id).map_or(id, |s| &s.name),
      revision: displayed.map(|d| d.revision).or(preview),
      version,
      draft,
      bookmark: mark,
      preview: preview.is_some(),
      from_preview,
    })
  }

  pub(in crate::review) fn media_pool_origin(&self) -> Option<PoolOrigin<'_>> {
    self.preview.as_ref()?;
    if self.assets.open()
      || self.studio.pool_mode != studio::PoolMode::Index
        && matches!(self.studio.scope, studio::Scope::All | studio::Scope::Files)
    {
      return None;
    }
    let id = self.tape.sequence_id.as_deref();
    let displayed = self.displayed_revision();
    let side = self.pool_side();
    Some(PoolOrigin {
      sequence_id: id,
      name: id.map(|id| self.sequence(id).map_or(id, |s| &s.name)),
      revision: self
        .comparison_revision()
        .or_else(|| displayed.map(|d| d.revision)),
      version: if let Some((_, _, version)) = side {
        version
      } else {
        displayed.map_or_else(|| self.preview.as_ref()?.version, |d| d.version)
      },
      side: side.map(|(label, _, _)| label),
      color: side.map_or(ACCENT, |(_, color, _)| color),
      preview: side.is_none() && self.tape.historical.is_some(),
    })
  }
}

pub(in crate::review) struct PoolOrigin<'a> {
  sequence_id: Option<&'a str>,
  name: Option<&'a str>,
  revision: Option<u64>,
  version: Option<u64>,
  side: Option<&'static str>,
  pub(in crate::review) color: u32,
  preview: bool,
}

impl PoolOrigin<'_> {
  pub(in crate::review) fn badge(&self) -> Option<String> {
    let id = identity(
      self.revision,
      self.version.filter(|_| self.revision.is_none()),
    );
    match self.side {
      Some(side) if id.is_empty() => Some(side.to_owned()),
      Some(side) => Some(format!("{side} {id}")),
      None if self.preview && !id.is_empty() => Some(id),
      _ => None,
    }
  }

  pub(in crate::review) fn tip(&self) -> String {
    let prefix = self
      .side
      .map_or_else(|| "Revision preview".into(), |s| format!("Comparison {s}"));
    [
      prefix,
      self.name.unwrap_or_default().to_owned(),
      identity(self.revision, self.version),
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(" · ")
  }

  pub(in crate::review) fn state(&self) -> Value {
    json!({
      "sequence_id":self.sequence_id, "name":self.name, "revision":self.revision,
      "version":self.version, "side":self.side.map(str::to_ascii_lowercase), "preview":self.preview,
    })
  }
}
