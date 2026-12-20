use super::*;
use crate::folders::Proposal;
use panels::{detail, section};

impl Review {
  pub(super) fn folder_title(&self, folder: Option<&Id>) -> String {
    match folder {
      Some(id) => self.folders.name(id),
      None => self.files.folder.clone(),
    }
  }

  pub(super) fn file_location(&self, folder: Option<&Id>, path: &str) -> String {
    let Some(id) = folder else {
      return path.to_owned();
    };
    let name = self.folders.name(id);
    let duplicate = name == self.files.folder
      || self
        .folders
        .rows
        .iter()
        .any(|r| r.id != *id && self.folders.name(&r.id) == name);
    if duplicate {
      format!("{name} ({id})/{path}")
    } else {
      format!("{name}/{path}")
    }
  }

  pub(super) fn pick_button(
    &self,
    cx: &mut Context<Self>,
    index: usize,
    folder: Option<Id>,
  ) -> Stateful<Div> {
    let busy = self.folders.progress().is_some() || self.files.editing();
    let label = match &folder {
      Some(id) => format!("Reconnect {} to another folder", self.folders.name(id)),
      None => "Choose a folder or media files".to_owned(),
    };
    let glyph = if folder.is_some() {
      Icon::Link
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
    if let Some(error) = state.error.as_ref().or(state.settings_error.as_ref()) {
      panel = panel.child(section().child(detail(error.clone()).text_color(rgb(AMBER))));
    }
    if let Some(proposal) = &state.proposal {
      return panel.child(self.confirm_folder(proposal, cx));
    }
    if let Some(id) = &state.forget {
      let name = state.name(id);
      let token = self.model.status.token;
      return panel.child(section().gap_2()
        .child(strong(format!("Disconnect {name}?"),TEXT,13.))
        .child(detail("This Mac will forget the location. All working files and revisions will keep their references. Original files stay in place."))
        .child(clickable("confirm-disconnect","Disconnect this folder on this Mac")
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
    for (i, row_data) in std::iter::once(None)
      .chain(state.rows.iter().map(Some))
      .enumerate()
    {
      let folder = row_data.map(|row| row.id.clone());
      let selected = folder == self.files.folder_id;
      let connected = row_data.is_none_or(|r| r.connected);
      let name = self.folder_title(folder.as_ref());
      let subtitle = match row_data {
        Some(r) if !connected => format!("Disconnected  ·  {}", count_label(r.files, "file")),
        Some(r) => format!("{}  ·  {}", r.id, count_label(r.files, "file")),
        None => "Project folder".to_owned(),
      };
      let hint = if let Some(dir) = folder.as_ref().and_then(|id| state.locations.directory(id)) {
        format!("Browse {}", dir.display())
      } else if !connected {
        format!("Reconnect {name}")
      } else {
        format!("Browse {name}")
      };
      let target = folder.clone();
      let color = if !connected {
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
        .h(px(54.))
        .pr_1()
        .rounded(px(6.))
        .when(selected, |s| s.bg(rgb(SELECTED)))
        .child(browse);
      if let Some(id) = folder {
        item = item.child(self.pick_button(cx, i, Some(id.clone())));
        if connected {
          item = item.child(
            icon(
              ("disconnect-folder", i),
              Icon::Unlink,
              format!("Disconnect {} on this Mac", state.name(&id)),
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
    panel.child(rows).child(section().child(detail(
      "Choose a folder to browse new files. Issues and linked files cover the whole project.",
    )))
  }

  pub fn leave_folders(&mut self, w: &mut Window, c: &mut Context<Self>) {
    if self.folders.proposal.is_some() || self.folders.forget.is_some() {
      self.folders.reset();
      c.notify();
    } else {
      self.apply(Action::FolderPanel { open: false }, w, c);
    }
  }

  fn confirm_folder(&self, p: &Proposal, cx: &mut Context<Self>) -> Div {
    let check = &p.check;
    let count = check.problems.len();
    let partial = count > 0;
    let eligible = check.eligible(true);
    let name = p
      .directory
      .file_name()
      .unwrap_or_default()
      .to_string_lossy()
      .into_owned();
    let mut text = section()
      .gap_2()
      .child(strong(
        if p.reconnect {
          "Reconnect originals"
        } else {
          "Reference in place"
        },
        TEXT,
        13.,
      ))
      .child(
        row()
          .gap_2()
          .child(Icon::Folder.draw(MINT, 17.))
          .child(strong(name, TEXT, 14.)),
      )
      .child(detail(p.directory.display().to_string()))
      .child(detail(
        "Only this Mac remembers the folder. Originals stay in place.",
      ))
      .child(mono(check.folder.to_string(), SOFT, 11.));
    if check.verified + count > 0 {
      text = text
        .child(strong(
          format!("{} matched  ·  {count} unresolved", check.verified),
          if partial { AMBER } else { MINT },
          12.,
        ))
        .child(detail(format!(
          "{} sampled  ·  {} full SHA-256",
          check.verified - check.full,
          check.full
        )));
    }
    if !p.files.is_empty() {
      text = text.child(detail(format!(
        "{} selected for review. You can change the selection before importing.",
        count_label(p.files.len(), "file")
      )));
    }
    if partial {
      text = text.child(
        detail(if eligible {
          "Missing files will stay offline."
        } else {
          "Choose another folder. The current location will stay unchanged."
        })
        .text_color(rgb(AMBER)),
      );
    }
    let mut list = column()
      .flex_1()
      .id("check-results")
      .overflow_y_scroll()
      .child(text);
    for (id, state) in check.problems.iter().take(100) {
      let path = self
        .model
        .project
        .get(id)
        .ok()
        .and_then(|entry| match &entry.object {
          Object::Media(media) => Some(media.path.to_owned()),
          _ => None,
        })
        .unwrap_or_else(|| id.to_string());
      list = list.child(section().child(strong(path, TEXT, 12.)).child(txt(
        crate::media_files::state_name(*state),
        AMBER,
        11.,
      )));
    }
    if count > 100 {
      list = list.child(section().child(detail(format!("{} more unresolved files", count - 100))));
    }
    let label = if !eligible {
      "Choose another folder"
    } else if partial {
      "Connect matching files"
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
      .on_click(cx.listener(move |v, _, _, c| {
        if !eligible {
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
      .child(section().child(confirm))
  }
}
