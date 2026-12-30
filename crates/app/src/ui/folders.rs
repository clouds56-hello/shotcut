use super::*;
use crate::folders::Proposal;
use panels::{detail, section};
#[cfg(windows)]
mod network;

fn display_folder(path: &std::path::Path) -> String {
  let path = path.to_string_lossy();
  #[cfg(windows)]
  if let Some(unc) = path.strip_prefix(r"\\?\UNC\") {
    return format!(r"\\{unc}");
  } else if let Some(disk) = path.strip_prefix(r"\\?\") {
    return disk.to_owned();
  }
  path.into_owned()
}

impl Review {
  pub(super) fn folder_title(&self, folder: Option<&Id>) -> String {
    match folder {
      Some(id) => self.folder_label(id),
      None => self.files.folder.clone(),
    }
  }

  pub(super) fn file_location(&self, folder: Option<&Id>, path: &str) -> String {
    let Some(id) = folder else {
      return path.to_owned();
    };
    format!("{}/{path}", self.folder_label(id))
  }

  pub(super) fn pick_button(
    &self,
    cx: &mut Context<Self>,
    index: usize,
    folder: Option<Id>,
  ) -> Stateful<Div> {
    let busy = self.folders.progress().is_some() || self.files.editing();
    let label = match &folder {
      Some(id) => format!("Reconnect {} to another folder", self.folder_label(id)),
      None if cfg!(windows) => "Choose a media folder · Local, mapped drive or SMB path".to_owned(),
      None => "Choose a folder or media files".to_owned(),
    };
    let glyph = if folder.is_some() {
      Icon::Link
    } else if cfg!(windows) {
      Icon::Folder
    } else {
      Icon::Import
    };
    icon(("pick-folder", index), glyph, label, false)
      .size(px(26.))
      .when(busy, |s| s.opacity(0.4).cursor_default())
      .when(!busy, |s| {
        s.on_click(cx.listener(move |v, _, w, c| {
          if v.find.is_some() {
            v.finish_find(false, w, c);
          }
          v.choose_folder(folder.clone(), c);
        }))
      })
  }

  pub(super) fn folder_browser(&self, width: f32, cx: &mut Context<Self>) -> Div {
    let state = &self.folders;
    let confirming = state.proposal.is_some() || state.forget.is_some();
    #[cfg(windows)]
    let confirming = confirming || state.address.is_some();
    let header = row()
      .h(px(45.))
      .px_2()
      .gap_2()
      .flex_none()
      .border_b_1()
      .border_color(rgb(EDGE))
      .child(
        icon(
          "back-files",
          Icon::Back,
          if confirming {
            "Cancel and show folders    Esc"
          } else {
            "Return to media files    Esc"
          },
          false,
        )
        .on_click(cx.listener(|v, _, w, c| v.leave_folders(w, c))),
      )
      .child(
        strong(
          if confirming {
            "Folder settings"
          } else {
            "Source folders"
          },
          TEXT,
          13.,
        )
        .flex_1(),
      )
      .when(!confirming && cfg!(windows), |s| {
        let busy = state.progress().is_some() || self.files.editing();
        s.child(
          icon(
            "pick-files",
            Icon::Import,
            "Choose media files in one folder",
            false,
          )
          .size(px(26.))
          .when(busy, |el| el.opacity(0.4).cursor_default())
          .when(!busy, |el| {
            el.on_click(cx.listener(|v, _, _, c| v.choose_media(None, false, c)))
          }),
        )
      })
      .when(!confirming, |s| s.child(self.pick_button(cx, 0, None)));
    let mut panel = column()
      .w(px(width))
      .flex_none()
      .bg(rgb(PANEL))
      .border_r_1()
      .border_color(rgb(DARK))
      .child(header);
    if let Some(label) = state.progress() {
      panel = panel.child(section().child(txt(label, BLUE, 12.)));
    }
    #[cfg(windows)]
    if let Some(address) = &state.address {
      return panel.child(self.network_address(address, cx));
    }
    if let Some(error) = state.error.as_ref().or(state.settings_error.as_ref()) {
      panel = panel.child(section().child(detail(error.clone()).text_color(rgb(AMBER))));
    }
    if let Some(proposal) = &state.proposal {
      return panel.child(self.confirm_folder(proposal, cx));
    }
    if let Some(id) = &state.forget {
      let name = self.folder_label(id);
      let token = self.model.status.token;
      return panel.child(section().gap_2()
        .child(strong(format!("Disconnect {name}?"),TEXT,13.))
        .child(detail("This computer will forget the location. All working files and revisions will keep their references. Original files stay in place."))
        .child(clickable("confirm-disconnect","Disconnect this folder on this computer")
          .h(px(32.)).rounded(px(5.)).gap_2().bg(rgb(RAISED)).hover(|s|s.bg(rgb(HOVER))).justify_center()
          .child(Icon::Unlink.draw(AMBER,16.)).child(strong("Disconnect folder",AMBER,12.))
          .on_click(cx.listener(move|v,_,_,c|{
            if let Err(e)=v.active_session().and_then(|s|v.folders.disconnect(s,token)){
              v.folders.error=Some(e.to_string());
            }
            c.notify();
          }))));
    }
    let disabled = state.progress().is_some() || self.files.editing();
    let mut rows = column()
      .id("source-folders")
      .overflow_y_scroll()
      .flex_1()
      .p_2()
      .gap_1();
    let a = self.missing_original(true);
    let b = self.missing_original(false);
    #[cfg(windows)]
    {
      rows = rows.child(self.network_button(None, disabled, cx));
    }
    let offline = |id: &Id| match (
      a.is_some_and(|m| &m.folder == id),
      b.is_some_and(|m| &m.folder == id),
    ) {
      (true, true) => Some("Offline in A and B"),
      (true, false) => Some("Offline in A"),
      (false, true) if self.model.reference.is_some() => Some("Offline in B"),
      (false, true) => Some("Offline"),
      _ => None,
    };
    let affected = state.rows.iter().filter(|r| offline(&r.id).is_some());
    let remaining = state.rows.iter().filter(|r| offline(&r.id).is_none());
    for (i, row_data) in affected
      .map(Some)
      .chain([None])
      .chain(remaining.map(Some))
      .enumerate()
    {
      let folder = row_data.map(|row| row.id.clone());
      let issue = folder.as_ref().and_then(offline);
      let selected = folder == self.files.folder_id;
      let connected = row_data.is_none_or(|r| r.connected);
      let name = self.folder_title(folder.as_ref());
      let subtitle = match row_data {
        Some(r) if r.reference_only > 0 => {
          format!("Working  {}  ·  Only in A  {}", r.files, r.reference_only)
        }
        Some(r) if !connected => format!("Disconnected  ·  {}", count_label(r.files, "file")),
        Some(r) if r.network => {
          let service = state
            .locations
            .directory(&r.id)
            .and_then(|path| review_media::RemoteAddress::from_host(path).ok().flatten())
            .map_or("SMB", |address| address.service().name());
          format!("{service}  ·  {} linked", r.files)
        }
        Some(r) => count_label(r.files, "file"),
        None => "Project folder".to_owned(),
      };
      let example = row_data.and_then(|r| {
        if let Some(m) = a.into_iter().chain(b).find(|m| m.folder == r.id) {
          return Some(m.path.clone());
        }
        if r.connected {
          return None;
        }
        let graph = if r.files == 0 {
          self.model.reference.as_ref()?.project.as_ref()
        } else {
          &self.model.project
        };
        let entry = graph.get(r.example.as_ref()?).ok()?;
        match &entry.object {
          Object::Media(m) => Some(m.path.clone()),
          _ => None,
        }
      });
      let hint = if let Some(dir) = folder.as_ref().and_then(|id| state.locations.directory(id)) {
        format!("Browse {}", display_folder(dir))
      } else if !connected {
        format!("Reconnect {name}")
      } else {
        format!("Browse {name}")
      };
      let target = folder.clone();
      let color = if !connected || issue.is_some() {
        AMBER
      } else if selected {
        MINT
      } else {
        SOFT
      };
      let browse = clickable(("folder-browse", i), hint)
        .h_full()
        .flex_1()
        .gap_2()
        .px_1()
        .rounded(px(5.))
        .hover(|s| s.bg(rgb(HOVER)))
        .child(Icon::Folder.draw(color, 17.))
        .child(
          column()
            .flex_1()
            .gap_1()
            .child(strong(name, TEXT, 12.))
            .when_some(issue, |b, title| b.child(txt(title, AMBER, 11.)))
            .when_some(example.clone(), |b, path| b.child(txt(path, SOFT, 11.)))
            .child(txt(subtitle, color, 11.)),
        )
        .when(disabled, |s| s.opacity(0.5).cursor_default())
        .when(!disabled, |s| {
          s.on_click(cx.listener(move |v, _, w, c| {
            if connected {
              v.apply(
                Action::BrowseFolder {
                  folder: target.clone(),
                },
                w,
                c,
              );
            } else {
              v.choose_folder(target.clone(), c);
            }
          }))
        });
      let mut item = row()
        .flex_none()
        .h(px(if issue.is_some() {
          90.
        } else if example.is_some() {
          70.
        } else {
          54.
        }))
        .pr_1()
        .rounded(px(6.))
        .when(selected, |s| s.bg(rgb(SELECTED)))
        .child(self.trace_control(
          format!(
            "browse-folder-{}",
            folder.as_ref().map_or("project", Id::as_str)
          ),
          row().flex_1().h_full().min_w_0().child(browse),
        ));
      if let Some(id) = folder {
        #[cfg(windows)]
        {
          item = item.child(self.network_button(Some(id.clone()), disabled, cx));
        }
        item = item.child(self.pick_button(cx, i, Some(id.clone())));
        if connected {
          item = item.child(
            icon(
              ("disconnect-folder", i),
              Icon::Unlink,
              format!("Disconnect {} on this computer", self.folder_label(&id)),
              false,
            )
            .size(px(25.))
            .when(disabled, |s| s.opacity(0.4).cursor_default())
            .when(!disabled, |s| {
              s.on_click(cx.listener(move |v, _, _, c| {
                v.folders.reset();
                v.folders.forget = Some(id.clone());
                c.notify();
              }))
            }),
          );
        }
      }
      rows = rows.child(item);
    }
    panel
      .child(rows)
      .child(section().child(detail(if a.is_some() || b.is_some() {
        "Use the link beside the offline folder to check its new location."
      } else if cfg!(windows) {
        "Choose local files or connect an SMB, WebDAV, S3 or SFTP folder."
      } else {
        "Choose a folder to browse new files. Issues and linked files cover the whole project."
      })))
  }

  pub fn leave_folders(&mut self, w: &mut Window, c: &mut Context<Self>) {
    #[cfg(windows)]
    if self.folders.address.is_some() {
      self.leave_network_address(w, c);
      c.notify();
      return;
    }
    if self.folders.proposal.is_some() || self.folders.forget.is_some() {
      self.folders.reset();
      c.notify();
    } else {
      self.apply(Action::FolderPanel { open: false }, w, c);
    }
  }

  fn folder_choice(&self, p: &Proposal) -> Div {
    let check = &p.check;
    let leaf = |path: &std::path::Path| {
      if let Ok(Some(address)) = review_media::RemoteAddress::from_host(path) {
        return address.label().to_owned();
      }
      review_media::folder_name(path)
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
    };
    let next = leaf(&p.directory);
    if !p.reconnect {
      return section()
        .gap_2()
        .child(strong("Reference in place", TEXT, 13.))
        .child(
          row()
            .gap_2()
            .child(Icon::Folder.draw(MINT, 16.))
            .child(strong(next, TEXT, 14.)),
        )
        .child(detail(display_folder(&p.directory)))
        .child(detail(
          "Only this computer remembers the folder. Originals stay in place.",
        ));
    }
    let known = self.folders.locations.directory(&check.folder);
    let collision = known.is_some_and(|dir| !check.current_location && leaf(dir) == next);
    let title = |path: &std::path::Path| {
      if collision {
        if let Ok(Some(address)) = review_media::RemoteAddress::from_host(path) {
          return address.label_suffix(2).to_owned();
        }
        if let Some(parent) = path.parent().and_then(review_media::folder_name) {
          return format!("{}/{}", parent.to_string_lossy(), leaf(path));
        }
      }
      leaf(path)
    };
    let current = if collision {
      title(known.unwrap())
    } else {
      self.folder_label(&check.folder)
    };
    let proposed = if check.current_location {
      current.clone()
    } else {
      check
        .assigned_to
        .as_ref()
        .map_or_else(|| title(&p.directory), |id| self.folder_label(id))
    };
    let pane = |caption: &'static str, name: String, color| {
      column()
        .min_w_0()
        .flex_1()
        .gap_1()
        .child(txt(caption, SOFT, 11.))
        .child(
          detail(name)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(color)),
        )
    };
    let left = if known.is_some() {
      "Current"
    } else {
      "Disconnected"
    };
    let right = if check.current_location {
      "Same folder"
    } else {
      "Proposed"
    };
    let mut card = section()
      .gap_2()
      .child(strong("Reconnect originals", TEXT, 13.))
      .child(
        row()
          .gap_2()
          .child(pane(left, current.clone(), TEXT))
          .child(Icon::Arrow.draw(DIM, 14.))
          .child(pane(
            right,
            proposed.clone(),
            if check.eligible(true) { MINT } else { AMBER },
          )),
      );
    if collision
      && current == proposed
      && let Some(path) = known
    {
      card = card
        .child(txt("Current location", SOFT, 11.))
        .child(detail(display_folder(path)))
        .child(txt("Proposed location", SOFT, 11.));
    }
    card.child(detail(display_folder(&p.directory)))
  }

  fn confirm_folder(&self, p: &Proposal, cx: &mut Context<Self>) -> Div {
    let check = &p.check;
    let count = check.unresolved();
    let partial = count > 0;
    let eligible = check.eligible(true);
    let mut text = self.folder_choice(p);
    if check.verified() + count > 0 {
      text = text.child(strong(
        format!("{} matched  ·  {count} unresolved", check.verified()),
        if partial { AMBER } else { MINT },
        12.,
      ));
      if check.verified() > 0 {
        text = text.child(detail(format!(
          "{} sampled  ·  {} full SHA-256",
          check.verified() - check.full(),
          check.full()
        )));
      }
    }
    if let Some(other) = &check.reference_only {
      let working = check.working.verified + check.working.problems.len();
      let earlier = other.verified + other.problems.len();
      text = text.child(detail(format!(
        "Working copy  {working}   ·   Only in A  {earlier}"
      )));
    }
    if !p.files.is_empty() {
      text = text.child(detail(format!(
        "{} selected for review. You can change the selection before importing.",
        count_label(p.files.len(), "file")
      )));
    }
    let note = if let Some(id) = &check.assigned_to {
      Some(format!(
        "Already connected as {}. Choose a different location.",
        self.folder_label(id)
      ))
    } else if partial && eligible {
      Some("Missing originals will stay offline.".to_owned())
    } else if partial {
      Some(
        "This folder cannot supply the originals. The current location stays unchanged.".to_owned(),
      )
    } else if check.current_location
      && review_media::RemoteAddress::from_host(&p.directory).is_ok_and(|a| a.is_some())
    {
      Some("Reconnect with the current account and retry this folder’s originals.".to_owned())
    } else if check.current_location {
      Some("The location is unchanged. Retry offline pictures and sound.".to_owned())
    } else if p.reconnect {
      Some("This location applies to all working copies and revisions on this computer.".to_owned())
    } else {
      None
    };
    if let Some(message) = note {
      let color = if partial || !eligible { AMBER } else { SOFT };
      text = text.child(detail(message).text_color(rgb(color)));
    }
    let mut list = column()
      .flex_1()
      .id("check-results")
      .overflow_y_scroll()
      .child(text);
    let originals = check.working.problems.iter().map(|(id, s)| (id, s, false));
    let extra = check
      .reference_only
      .iter()
      .flat_map(|r| r.problems.iter())
      .map(|(id, s)| (id, s, true));
    for (id, state, earlier) in originals.chain(extra).take(100) {
      let graph = if earlier {
        p.reference.as_deref()
      } else {
        Some(self.model.project.as_ref())
      };
      let failed = if earlier {
        check.reference_only.as_ref()
      } else {
        Some(&check.working)
      }
      .and_then(|files| files.failed_members.get(id));
      let path = graph
        .and_then(|g| g.get(id).ok())
        .and_then(|entry| match &entry.object {
          Object::Media(media) => Some(media.path.to_owned()),
          _ => None,
        })
        .unwrap_or_else(|| id.to_string());
      list = list.child(
        section()
          .child(
            row()
              .gap_2()
              .when(check.reference_only.is_some(), |row| {
                row.child(card(
                  if earlier { "A" } else { "B" },
                  if earlier { BLUE } else { MINT },
                  RAISED,
                ))
              })
              .child(strong(path, TEXT, 12.)),
          )
          .when_some(failed, |row, member| {
            row.child(detail(member.clone()).text_color(rgb(AMBER)))
          })
          .child(txt(crate::media_files::state_name(*state), AMBER, 11.)),
      );
    }
    if count > 100 {
      list = list.child(section().child(detail(format!("{} more unresolved files", count - 100))));
    }
    let label = if !eligible {
      "Choose another folder"
    } else if partial {
      "Connect matching files"
    } else if check.current_location {
      "Retry originals"
    } else if p.reconnect {
      "Reconnect folder"
    } else {
      "Connect and review"
    };
    let target = p.reconnect.then(|| check.folder.clone());
    let confirm = clickable("confirm-folder", label)
      .h(px(33.))
      .gap_2()
      .rounded(px(5.))
      .justify_center()
      .bg(rgb(SELECTED))
      .hover(|s| s.bg(rgb(0x2b534f)))
      .child(Icon::Link.draw(MINT, 16.))
      .child(strong(label, MINT, 12.))
      .on_click(cx.listener(move |v, _, _window, c| {
        if !eligible {
          #[cfg(windows)]
          if v
            .folders
            .proposal
            .as_ref()
            .is_some_and(|p| review_media::is_network_folder(&p.directory))
          {
            v.enter_network_address(target.clone(), _window, c);
            return;
          }
          v.choose_folder(target.clone(), c);
        } else if let Err(e) = v
          .active_session()
          .and_then(|s| v.folders.connect(s, partial))
        {
          v.folders.error = Some(e.to_string());
        }
        c.notify();
      }));
    column()
      .flex_1()
      .child(list)
      .child(section().child(self.trace_control("confirm-folder", div().w_full().child(confirm))))
  }
}
