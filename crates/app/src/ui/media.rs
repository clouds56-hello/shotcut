use super::counts::Count;
use super::*;
mod renders;
use crate::media_files::{Group, state_name};
use crate::preview::FileSample;
use panels::{detail, kind, section};
use review_core::Media;
use std::path::Path;

fn file_icon(path: &str) -> Icon {
  match path
    .rsplit('.')
    .next()
    .unwrap_or_default()
    .to_ascii_lowercase()
    .as_str()
  {
    "mov" | "mp4" | "m4v" | "osv" => Icon::Video,
    "png" | "jpg" | "jpeg" => Icon::Image,
    "cube" => Icon::Color,
    _ => Icon::Music,
  }
}

fn check(selected: bool) -> Div {
  row()
    .size(px(15.))
    .flex_none()
    .justify_center()
    .rounded(px(4.))
    .border_1()
    .border_color(rgb(if selected { MINT } else { DIM }))
    .when(selected, |s| {
      s.bg(rgb(SELECTED)).child(Icon::Check.draw(MINT, 13.))
    })
}

impl Review {
  pub(super) fn media_browser(&self, width: f32, compact: bool, cx: &mut Context<Self>) -> Div {
    if self.folders.open {
      return self.folder_browser(width, cx);
    }
    let files = &self.files;
    let busy = files.progress().is_some();
    let header = row()
      .h(px(45.))
      .flex_none()
      .px_2()
      .gap_2()
      .border_b_1()
      .border_color(rgb(EDGE))
      .child(button(
        cx,
        "files-back",
        Icon::Back,
        "Return to library    Esc",
        false,
        Action::MediaPanel { open: false },
      ))
      .child(
        clickable("folder-panel", "Browse or reconnect source folders")
          .flex_1()
          .min_w_0()
          .gap_1()
          .rounded(px(4.))
          .hover(|s| s.bg(rgb(HOVER)))
          .child(
            column()
              .flex_1()
              .child(self.trace_control(
                "folder-panel",
                strong(
                  if width < 270. { "Files" } else { "Media files" },
                  TEXT,
                  13.,
                ),
              ))
              .child(txt(self.folder_title(files.folder_id.as_ref()), SOFT, 11.)),
          )
          .child(Icon::Down.draw(SOFT, 14.))
          .on_click(cx.listener(|v, _, w, c| v.apply(Action::FolderPanel { open: true }, w, c))),
      )
      .child(self.pick_button(cx, 0, None))
      .child(self.find_button(cx))
      .child(self.trace_control(
        "files-refresh",
        div().flex_none().child(button(
          cx,
          "files-refresh",
          Icon::Refresh,
          "Check folder and retry missing media",
          busy,
          Action::MediaPanel { open: true },
        )),
      ));

    let mut tabs = row()
      .id("media-tabs")
      .role(gpui::Role::TabList)
      .aria_label("Media files")
      .h(px(38.))
      .flex_none()
      .px_2()
      .gap_1()
      .border_b_1()
      .border_color(rgb(EDGE));
    for (i, (group, label)) in [
      (Group::Issues, "Issues"),
      (Group::New, "New"),
      (Group::Linked, "Linked"),
    ]
    .into_iter()
    .enumerate()
    {
      let selected = files.group == group;
      let count = files.listing.len(group);
      let total = files.total(group);
      let value = match total {
        None if files.error.is_some() => Count::Failed,
        None => Count::Loading,
        Some(n) if files.query.trim().is_empty() => Count::All(n),
        Some(n) => Count::Matches(count, n),
      };
      let color = if total.is_some_and(|n| n > 0) && group == Group::Issues {
        AMBER
      } else if selected {
        MINT
      } else {
        DIM
      };
      tabs = tabs.child(
        clickable(
          ("file-scope", i),
          format!("{label}    {}", value.description()),
        )
        .role(gpui::Role::Tab)
        .aria_selected(selected)
        .h_full()
        .min_w_0()
        .flex_1()
        .justify_center()
        .border_b_2()
        .border_color(rgb(if selected { color } else { PANEL }))
        .hover(|s| s.bg(rgb(HOVER)))
        .child(self.trace_control(
          format!("file-scope-{i}"),
          value.tab(label, (width - 24.) / 3., selected, false, color),
        ))
        .on_click(cx.listener(move |v, _, _, cx| {
          v.files.show(group);
          cx.notify();
        })),
      );
    }
    let count = files.listing.len(files.group);
    let mut panel = column()
      .w(px(width))
      .flex_none()
      .bg(rgb(PANEL))
      .border_r_1()
      .border_color(rgb(DARK))
      .child(header)
      .child(tabs)
      .children(self.find_bar(cx));
    if let Some(progress) = files.import_progress() {
      panel = panel.child(self.import_progress(progress, cx));
    } else if let Some(msg) = files.progress() {
      panel = panel.child(section().child(txt(msg, BLUE, 12.)));
    } else if let Some(msg) = &files.error {
      panel = panel.child(
        section().child(
          column()
            .id("folder-error")
            .max_h(px(76.))
            .overflow_y_scroll()
            .child(detail(msg.clone()).text_color(rgb(AMBER))),
        ),
      );
    } else if let Some(msg) = &files.notice {
      panel = panel.child(section().child(detail(msg.clone()).text_color(rgb(MINT))));
    }
    let unavailable = files.listing.report.folder_problem.is_some();
    if unavailable && !busy {
      let folder = files.folder_id.clone();
      let mut note = row().gap_2().child(
        column()
          .flex_1()
          .child(strong("Folder unavailable", AMBER, 12.))
          .child(detail(if folder.is_some() {
            "Reconnect this folder or attach the drive."
          } else {
            "Attach the drive and refresh."
          })),
      );
      if folder.is_some() {
        #[cfg(windows)]
        {
          note = note.child(self.network_button(folder.clone(), busy, cx));
        }
        note = note.child(self.pick_button(cx, 1, folder));
      }
      panel = panel.child(section().child(note));
    }
    let skipped = files.listing.report.unreadable.len();
    if skipped > 0 {
      panel = panel.child(section().child(txt(
        format!("{skipped} unreadable · Check permissions"),
        AMBER,
        11.,
      )));
    }
    let mut body = column().flex_1().p_2().overflow_hidden();
    if count > 0 {
      body = body.child(
        gpui::uniform_list(
          "folder-list",
          count,
          cx.processor(move |v, range: std::ops::Range<usize>, _, cx| {
            v.files.visible = range.clone();
            range
              .map(|index| v.file_row(index, compact, cx))
              .collect::<Vec<_>>()
          }),
        )
        .track_scroll(&files.scroll)
        .size_full(),
      );
    } else if !busy && files.error.is_none() && !(unavailable && files.group == Group::New) {
      body = body.child(section().child(detail(if !files.query.is_empty() {
        "No matches in this list. Clear the search or check another tab."
      } else {
        match files.group {
          Group::Issues => "All referenced files are present.",
          Group::New if !files.listing.linked.is_empty() => {
            "No new files. Open Linked to review imported originals."
          }
          Group::New => "No new files. Choose another folder or refresh after adding files.",
          Group::Linked => "No linked files yet.",
        }
      })));
    }
    panel = panel.child(body);
    if files.group == Group::New && (count != 0 || !files.selected.is_empty()) {
      panel = panel.child(self.import_controls(cx));
    }
    panel
  }

  fn file_row(&self, index: usize, compact: bool, cx: &mut Context<Self>) -> Div {
    let files = &self.files;
    let list = &files.listing;
    let new = files.group == Group::New;
    let mut input = None;
    let mut thumbnail = None;
    let mut unreadable = false;
    let mut issue = None;
    let (name, description, glyph, selected, tooltip) = if new {
      let file = list.file(index);
      let path = Path::new(&file.path);
      let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
      let parent = path
        .parent()
        .and_then(Path::to_str)
        .filter(|s| !s.is_empty());
      let mut desc = byte_count(file.bytes);
      let tile = row()
        .w(px(55.))
        .h(px(33.))
        .flex_none()
        .justify_center()
        .rounded(px(4.))
        .bg(rgb(DARK))
        .overflow_hidden();
      let mut tooltip = format!("Select {}", file.path);
      thumbnail = Some(match self.preview.files.samples.get(&file.path) {
        Some(Ok(FileSample::Picture(frame, kind))) => {
          let info = match kind.as_ref() {
            MediaKind::Frames(frames) => format!("{} PNG frames", frames.members.len()),
            MediaKind::Image { size } => format!("{} × {}", size.width, size.height),
            MediaKind::Video { duration, .. } => seconds(*duration),
            MediaKind::Panorama { duration, .. } => format!("360° · {}", seconds(*duration)),
            MediaKind::Lut3d { cube } => format!("3D LUT · {}³", cube.edge),
            MediaKind::Audio { .. } => unreachable!(),
          };
          desc = format!("{info}  ·  {desc}");
          tile.child(monitor::still(frame.clone()))
        }
        Some(Ok(FileSample::Audio(bins, duration))) => {
          desc = format!("{}  ·  {desc}", seconds(*duration));
          tile.px_1().child(plots::waveform(bins.clone(), BLUE))
        }
        Some(Err(error)) => {
          unreadable = true;
          tooltip = format!("{} · {error}", file.path);
          desc = format!("No preview  ·  {desc}");
          tile.child(Icon::Hidden.draw(AMBER, 16.))
        }
        None => tile.child(file_icon(&file.path).draw(DIM, 16.)),
      });
      if let Some(parent) = parent {
        desc = format!("{parent}  ·  {desc}");
      }
      (
        name,
        desc,
        file_icon(&file.path),
        files
          .selected
          .contains(&(files.folder_id.clone(), file.path.clone())),
        tooltip,
      )
    } else {
      let id = if files.group == Group::Issues {
        &list.issues[index]
      } else {
        &list.linked[index]
      };
      let Some(link) = files.link(id) else {
        return div();
      };
      let Ok(entry) = self.model.project.get(id) else {
        return div();
      };
      let matches = list.candidates(id).len();
      let mut desc = state_name(link.state).to_owned();
      if matches > 0 {
        desc.push_str(&format!(
          "  ·  {matches} possible {}",
          if matches == 1 { "match" } else { "matches" }
        ));
      }
      let location = self.file_location(
        link.folder.as_ref(),
        link.failed_member.as_deref().unwrap_or(&link.path),
      );
      if files.group == Group::Issues {
        issue = Some(state_name(link.state));
      }
      input = Some(id.clone());
      (
        entry.name.clone(),
        location.clone(),
        kind(&entry.object).0,
        self.model.source.as_ref() == Some(id),
        format!("Inspect {location}  ·  {desc}"),
      )
    };
    let color = if files.group == Group::Issues || unreadable {
      AMBER
    } else if selected {
      MINT
    } else {
      SOFT
    };
    let path = new.then(|| list.file(index).path.clone());
    let run = path.as_deref().and_then(|file| self.suggested_run(file));
    let description = if let Some(run) = run {
      format!("{} PNGs  ·  {description}", run.count)
    } else {
      description
    };
    // Leave three file targets above the frame-rate and import controls
    // in short windows. Keep the name, second line and thumbnail intact.
    let height = if compact { 41. } else { 54. };
    let row = column().w_full().h(px(height)).pb(px(3.)).child(
      clickable(("media-file", index), tooltip)
        .w_full()
        .h_full()
        .rounded(px(5.))
        .gap_2()
        .px_2()
        .when(selected, |r| r.bg(rgb(SELECTED)))
        .hover(|r| r.bg(rgb(HOVER)))
        .when_some(thumbnail, |s, thumb| s.child(thumb))
        .when(!new, |s| s.child(glyph.draw(color, 17.)))
        .child(
          column()
            .flex_1()
            .gap(px(if compact { 1. } else { 4. }))
            .child(
              row()
                .gap_1()
                .child(strong(name, TEXT, 12.).flex_1())
                .when_some(issue, |r, status| r.child(card(status, AMBER, RAISED))),
            )
            .child(txt(description, color, 11.)),
        )
        .when_some(run, |r, group| r.child(self.run_button(index, group, cx)))
        .when(new && run.is_none(), |r| r.child(check(selected)))
        .when(!new, |r| r.child(Icon::Arrow.draw(DIM, 13.)))
        .on_click(cx.listener(move |v, _, w, cx| {
          if let Some(path) = &path {
            v.files.select(path.clone());
            cx.notify();
          } else if let Some(id) = &input {
            v.panel = crate::review::Panel::Picture;
            v.show_inspector = true;
            v.apply(
              Action::SelectSource {
                layer: None,
                at: None,
                id: Some(id.clone()),
              },
              w,
              cx,
            );
          }
        })),
    );
    self.trace_control(format!("media-row-{index}"), row)
  }

  fn import_progress(
    &self,
    progress: &crate::media_files::Progress,
    cx: &mut Context<Self>,
  ) -> Div {
    use crate::media_files::Phase;
    let job = progress.job;
    let agent = progress.actor == review_store::Actor::Agent;
    let label = match progress.phase {
      Phase::Checking if progress.checked == progress.total => "Checking for changes…".into(),
      Phase::Checking => format!("Checking {} / {}", progress.checked, progress.total),
      Phase::Writing => "Adding to library…".into(),
      Phase::Stopping => "Stopping import…".into(),
      Phase::Completed => "Added to library".into(),
      Phase::Cancelled => "Import cancelled".into(),
      Phase::Failed => "Import failed".into(),
    };
    let cancel = icon(
      "cancel-import",
      Icon::Close,
      if agent {
        "Cancel the agent import"
      } else {
        "Cancel import and keep the selection"
      },
      false,
    )
    .size(px(24.))
    .on_click(cx.listener(move |v, _, _, c| {
      if let Err(e) = v.files.stop_import(job) {
        v.files.error = Some(e.to_string());
      }
      c.notify();
    }));
    let row = row()
      .gap_1()
      .when(agent, |r| r.child(Icon::Agent.draw(BLUE, 15.)))
      .child(txt(label, BLUE, 12.))
      .child(space())
      .when(progress.phase == Phase::Checking, |r| {
        r.child(self.trace_control("cancel-import", div().flex_none().child(cancel)))
      });
    section().py(px(4.)).child(row).child(
      div().h(px(2.)).w_full().bg(rgb(EDGE)).child(
        div()
          .h_full()
          .w(gpui::relative(
            progress.checked as f32 / progress.total.max(1) as f32,
          ))
          .bg(rgb(BLUE)),
      ),
    )
  }

  fn import_controls(&self, cx: &mut Context<Self>) -> Div {
    let files = &self.files;
    let count = files.selected.len();
    let enabled = files.progress().is_none();
    let render = files.render.as_ref();
    let grouped = render.and_then(|choice| choice.step.map(|step| (choice, step)));
    let ready = enabled
      && files.import_progress().is_none()
      && count > 0
      && grouped.is_none_or(|(choice, step)| step.times(choice.run.count as u64).is_ok());
    let token = self.model.status.token;
    let generation = self.folders.locations.generation;
    let n = files.listing.len(Group::New);
    let outside = files.outside_filter();
    let all = n > 0 && count - outside == n;
    let select = if all {
      "Deselect all matching files"
    } else {
      "Select all matching files"
    };
    section()
      .when(render.is_some(), |s| s.px(px(8.)).py(px(6.)))
      .when(outside > 0, |s| {
        s.child(txt(
          format!("{outside} selected outside this list"),
          AMBER,
          11.,
        ))
      })
      .when_some(render.filter(|_| grouped.is_none()), |s, choice| {
        s.child(row().child(self.render_toggle(choice, enabled, cx)))
      })
      .child(
        row()
          .h(px(26.))
          .gap_1()
          .when_some(grouped, |r, (choice, _)| {
            r.child(self.render_toggle(choice, enabled, cx))
          })
          .when(grouped.is_none(), |r| {
            r.child(
              clickable("full-import", "Save full SHA-256 for every selected file")
                .gap_2()
                .h(px(26.))
                .child(check(files.full))
                .child(self.trace_control("full-import", txt("Full SHA-256", SOFT, 12.)))
                .when(enabled, |el| {
                  el.on_click(cx.listener(|v, _, _, cx| {
                    v.files.full = !v.files.full;
                    cx.notify();
                  }))
                }),
            )
            .child(space())
          })
          .when(!enabled || n == 0, |s| {
            s.child(div().size(px(25.)).flex_none())
          })
          .when(enabled && n > 0, |s| {
            s.child(
              self.trace_control(
                "select-matches",
                div().flex_none().child(
                  icon("select-matches", Icon::SelectAll, select, all)
                    .size(px(25.))
                    .on_click(cx.listener(|v, _, _, c| {
                      v.files.toggle_matches();
                      c.notify();
                    })),
                ),
              ),
            )
          })
          .when(!enabled || count == 0, |s| {
            s.child(div().size(px(25.)).flex_none())
          })
          .when(enabled && count > 0, |s| {
            s.child(
              icon("clear-selected", Icon::Close, "Clear all selections", false)
                .size(px(25.))
                .on_click(cx.listener(|v, _, _, c| {
                  v.files.clear_selection();
                  c.notify();
                })),
            )
          }),
      )
      .when_some(grouped, |s, (choice, step)| {
        s.child(self.render_rate(choice, step, enabled, cx))
      })
      .child(
        self.trace_control(
          "confirm-import",
          div().w_full().flex_none().child(
            clickable(
              "confirm-import",
              "Import selected files into the working copy",
            )
            .mt_1()
            .w_full()
            .h(px(32.))
            .gap_2()
            .justify_center()
            .rounded(px(5.))
            .bg(rgb(if ready { SELECTED } else { RAISED }))
            .child(Icon::Import.draw(if ready { MINT } else { DIM }, 16.))
            .child(strong(
              if count == 0 {
                "Select files to import".into()
              } else if grouped.is_some() {
                "Import 1 render".to_owned()
              } else {
                format!("Import {}", count_label(count, "file"))
              },
              if ready { MINT } else { DIM },
              12.,
            ))
            .when(ready, |el| {
              el.hover(|s| s.bg(rgb(0x2b534f)))
                .on_click(cx.listener(move |v, _, _, cx| {
                  if let Err(e) = v
                    .active_session()
                    .and_then(|session| v.files.import(session, token, generation))
                  {
                    v.files.error = Some(e.to_string());
                  }
                  cx.notify();
                }))
            }),
          ),
        ),
      )
  }

  pub(super) fn locate_file(&self, cx: &mut Context<Self>) -> Div {
    row().h(px(32.)).child(
      clickable("locate", "Find matching files under the media root")
        .gap_2()
        .h_full()
        .child(Icon::Link.draw(AMBER, 16.))
        .child(strong("Locate file", AMBER, 12.))
        .on_click(cx.listener(|v, _, w, cx| v.apply(Action::MediaPanel { open: true }, w, cx))),
    )
  }

  pub(super) fn file_details(&self, id: &Id, media: &Media, cx: &mut Context<Self>) -> Div {
    let files = &self.files;
    let mut body = column().gap_2().flex_none().mt_1();
    let Some(link) = files.link(id) else {
      return body;
    };
    let offline = link.state.offline();
    body = body.child(strong(
      state_name(link.state),
      if offline { AMBER } else { MINT },
      12.,
    ));
    if let Some(missing) = &link.failed_member {
      body = body.child(detail(format!("Check frame · {missing}")).text_color(rgb(AMBER)));
    }
    if offline && let Some(folder) = &media.folder {
      let target = folder.clone();
      body = body.child(
        clickable("reconnect-source", "Reconnect all originals in this folder")
          .gap_2()
          .h(px(28.))
          .child(Icon::Link.draw(AMBER, 16.))
          .child(strong("Reconnect folder", AMBER, 12.))
          .on_click(cx.listener(move |v, _, w, c| {
            if v.find.is_some() {
              v.finish_find(false, w, c);
            }
            #[cfg(windows)]
            if v
              .folders
              .locations
              .directory(&target)
              .is_some_and(review_media::is_network_folder)
            {
              v.enter_network_address(Some(target.clone()), w, c);
              return;
            }
            v.choose_folder(Some(target.clone()), c);
          })),
      );
    }
    let Some(saved) = &media.identity else {
      return body.child(detail(
        "A saved identity is required to verify another file.",
      ));
    };
    body = body.child(mono(
      format!(
        "{}  ·  {}…",
        byte_count(saved.bytes),
        &saved.sample_sha256[..12]
      ),
      SOFT,
      11.,
    ));
    if !offline {
      return body;
    }
    let shots = &self.model.source_shots;
    if !shots.is_empty() {
      let names = shots
        .iter()
        .map(|id| self.model.label(id))
        .collect::<Vec<_>>();
      body = body.child(detail(format!(
        "{} affected · {}",
        count_label(names.len(), "shot"),
        names.join(", ")
      )));
    } else if let Ok(uses) = &self.model.occurrences
      && !uses.is_empty()
    {
      body = body.child(detail(format!(
        "{} in the project",
        count_label(uses.len(), "placement")
      )));
    }
    let candidates = files.listing.candidates(id);
    if candidates.is_empty() {
      return body.child(detail(
        "No match in the selected folder. Choose another folder or refresh after reconnecting the drive.",
      ));
    }
    body = body.child(strong(
      format!(
        "Sample matches · {}",
        self.folder_title(files.folder_id.as_ref())
      ),
      TEXT,
      12.,
    ));
    for (i, path) in candidates.iter().enumerate() {
      let active = self.model.candidate() == Some((id, path.as_str()));
      let action = if active {
        Action::Compare { revision: None }
      } else {
        Action::PreviewMatch {
          id: id.clone(),
          path: path.clone(),
        }
      };
      body = body.child(
        clickable(
          ("choose-match", i),
          if active {
            "Close candidate preview".to_owned()
          } else {
            format!("Preview {path} on A")
          },
        )
        .gap_2()
        .rounded(px(5.))
        .p_2()
        .flex_none()
        .bg(rgb(if active { SELECTED } else { RAISED }))
        .hover(|s| s.bg(rgb(HOVER)))
        .child(check(active))
        .child(column().flex_1().child(self.trace_control(
          format!("choose-match-{i}"),
          detail(path.clone()).text_color(rgb(TEXT)),
        )))
        .when(files.progress().is_none(), |r| {
          r.on_click(cx.listener(move |v, _, w, cx| v.apply(action.clone(), w, cx)))
        }),
      );
    }
    let Some((source, path)) = self.model.candidate().filter(|(source, _)| *source == id) else {
      return body;
    };
    let source = source.clone();
    let path = path.to_owned();
    let label = if saved.sha256.is_some() {
      "Verify full file and relink"
    } else {
      "Relink by sample"
    };
    if saved.sha256.is_none() {
      body = body.child(
        detail("Only a sample was saved. Changes outside that sample may go undetected.")
          .text_color(rgb(AMBER)),
      );
    }
    let token = self.model.status.token;
    let generation = self.folders.locations.generation;
    body.child(
      clickable("apply-link", label)
        .h(px(33.))
        .w_full()
        .flex_none()
        .gap_2()
        .justify_center()
        .bg(rgb(SELECTED))
        .rounded(px(5.))
        .child(Icon::Link.draw(MINT, 16.))
        .child(self.trace_control("apply-link", strong(label, MINT, 12.)))
        .when(files.progress().is_none(), |el| {
          el.hover(|s| s.bg(rgb(0x2b534f)))
            .on_click(cx.listener(move |v, _, _, cx| {
              if v.model.candidate() != Some((&source, path.as_str())) {
                return;
              }
              if let Err(e) = v.active_session().and_then(|session| {
                v.files
                  .relink(session, token, generation, source.clone(), path.clone())
              }) {
                v.files.error = Some(e.to_string());
              }
              cx.notify();
            }))
        }),
    )
  }
}
