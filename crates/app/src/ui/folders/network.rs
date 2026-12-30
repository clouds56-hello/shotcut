//! Host-only network entry shares the file picker's verification and consent.
use super::*;
use crate::{
  folders::NetworkAddress,
  ui::field::{Event, Field},
};
use anyhow::{Result, ensure};

impl Review {
  pub(super) fn network_button(
    &self,
    folder: Option<Id>,
    disabled: bool,
    cx: &mut Context<Self>,
  ) -> Div {
    let key = folder.as_ref().map_or_else(
      || "smb-folder".to_string(),
      |id| format!("smb-reconnect-{id}"),
    );
    let action = match &folder {
      None => clickable(
        SharedString::from(key.clone()),
        "Enter an SMB address or network path",
      )
      .w_full()
      .h(px(33.))
      .gap_2()
      .px_2()
      .rounded(px(5.))
      .bg(rgb(RAISED))
      .hover(|s| s.bg(rgb(HOVER)))
      .child(Icon::Network.draw(MINT, 16.))
      .child(strong("SMB folder…", TEXT, 12.)),
      Some(id) => icon(
        SharedString::from(key.clone()),
        Icon::Network,
        format!("Reconnect {} using an SMB address", self.folder_label(id)),
        false,
      )
      .size(px(25.)),
    };
    let button = action
      .when(disabled, |s| s.opacity(0.45).cursor_default())
      .when(!disabled, |s| {
        s.on_click(cx.listener(move |v, _, w, c| {
          v.enter_network_address(folder.clone(), w, c);
        }))
      });
    self.trace_control(key, div().flex_none().child(button))
  }

  fn enter_network_address(
    &mut self,
    folder: Option<Id>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if self.folders.progress().is_some() || self.files.editing() || !self.folders.open {
      return;
    }
    self.folders.reset();
    let input = cx.new(|c| Field::address(window, c));
    cx.subscribe_in(&input, window, |v, field, event, w, c| {
      if v.folders.address.as_ref().is_none_or(|a| &a.input != field) {
        return;
      }
      match event {
        Event::Change => {
          v.folders.error = field
            .read(c)
            .refused()
            .then(|| "Enter one line up to 4096 bytes.".into());
        }
        Event::Submit => v.submit_network_address(w, c),
        Event::Cancel => v.leave_network_address(w, c),
        Event::Blur => {
          if let Some(root) = &v.focus {
            w.focus(root, c);
          }
        }
      }
      c.notify();
    })
    .detach();
    self.folders.address = Some(NetworkAddress { folder, input });
    cx.notify();
  }

  pub(crate) fn leave_network_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if let Some(address) = &self.folders.address
      && address.input.read(cx).focus.is_focused(window)
      && let Some(root) = &self.focus
    {
      window.focus(root, cx);
    }
    self.folders.cancel_network();
  }

  fn submit_network_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if self.folders.progress().is_some() || self.files.editing() || !self.folders.open {
      return;
    }
    let Some(address) = &self.folders.address else {
      return;
    };
    let field = address.input.read(cx);
    if field.refused() || field.marked() {
      return;
    }
    let result = (|| -> Result<()> {
      ensure!(
        self.library_visible() && self.files.open,
        "Open Source folders first"
      );
      let folder = review_media::smb_folder(field.text())?;
      if self.offscreen {
        #[cfg(feature = "visual-tests")]
        self.check_network_fixture(window, &folder)?;
        #[cfg(not(feature = "visual-tests"))]
        anyhow::bail!("Choose network folders in the working window");
      }
      self
        .folders
        .check_network(self.active_session()?, self.model.status.token, folder)
    })();
    if let Err(error) = result {
      self.folders.error = Some(error.to_string());
    } else if let Some(root) = &self.focus {
      window.focus(root, cx);
    }
    cx.notify();
  }

  pub(super) fn network_address(&self, address: &NetworkAddress, cx: &mut Context<Self>) -> Div {
    let title = address.folder.as_ref().map_or_else(
      || "SMB folder".to_owned(),
      |id| format!("Reconnect {}", self.folder_label(id)),
    );
    let mut body = section().gap_2().child(
      row()
        .gap_2()
        .child(Icon::Network.draw(MINT, 16.))
        .child(strong(title, TEXT, 13.)),
    );
    if self.folders.progress().is_none() {
      let field = address.input.read(cx);
      let disabled =
        self.files.editing() || field.refused() || field.marked() || field.text().is_empty();
      let check = clickable("check-smb", "Check this network folder    Enter")
        .h(px(32.))
        .w_full()
        .justify_center()
        .gap_2()
        .rounded(px(5.))
        .bg(rgb(RAISED))
        .hover(|s| s.bg(rgb(HOVER)))
        .child(Icon::Arrow.draw(MINT, 16.))
        .child(strong("Check folder", TEXT, 12.))
        .when(disabled, |s| s.opacity(0.45).cursor_default())
        .when(!disabled, |s| {
          s.on_click(cx.listener(|v, _, w, c| v.submit_network_address(w, c)))
        });
      // Keep the destination visible before Windows contacts it, even when
      // the input is horizontally scrolled to the end of a long path.
      let hint = review_media::smb_folder(field.text())
        .ok()
        .and_then(|path| {
          use std::path::{Component, Prefix};
          let Component::Prefix(prefix) = path.components().next()? else {
            return None;
          };
          let Prefix::UNC(host, share) = prefix.kind() else {
            return None;
          };
          Some(
            column()
              .child(detail(format!("Server   {}", host.to_string_lossy())))
              .child(detail(format!("Share    {}", share.to_string_lossy()))),
          )
        })
        .unwrap_or_else(|| {
          column()
            .child(mono("smb://server/share", SOFT, 12.))
            .child(mono(r"\\server\share\folder", SOFT, 12.))
        });
      body = body.child(hint)
        .child(self.trace_control("smb-address", row().w_full().h(px(32.)).px_2()
          .bg(rgb(BG)).rounded(px(5.)).border_1().border_color(rgb(BLUE)).child(address.input.clone())))
        .child(self.trace_control("smb-check", div().w_full().child(check)))
        .child(detail("Windows handles sign-in. Leave passwords out of the address. Check the folder before linking it."));
    }
    body
  }
}
