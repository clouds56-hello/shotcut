//! Host-only network entry shares the file picker's verification and consent.
use super::*;
use crate::{
  folders::NetworkAddress,
  ui::field::{Event, Field},
};
use anyhow::{Result, ensure};

impl Review {
  pub(in crate::ui) fn network_button(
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
        "Enter an SMB, WebDAV, S3 or SFTP address",
      )
      .w_full()
      .h(px(33.))
      .gap_2()
      .px_2()
      .rounded(px(5.))
      .bg(rgb(RAISED))
      .hover(|s| s.bg(rgb(HOVER)))
      .child(Icon::Network.draw(MINT, 16.))
      .child(strong("Network folder…", TEXT, 12.)),
      Some(id) => icon(
        SharedString::from(key.clone()),
        Icon::Network,
        format!(
          "Reconnect {} using a network address",
          self.folder_label(id)
        ),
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

  pub(in crate::ui) fn enter_network_address(
    &mut self,
    folder: Option<Id>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if self.folders.progress().is_some() || self.files.editing() {
      return;
    }
    if !self.folders.open {
      self.apply(Action::FolderPanel { open: true }, window, cx);
      if !self.folders.open {
        return;
      }
    }
    // Select the previous destination so Enter retries it and typing
    // replaces it. Only a local check may initiate a connection.
    let previous = self
      .folders
      .proposal
      .as_ref()
      .map(|p| p.directory.as_path())
      .or_else(|| self.folders.locations.directory(folder.as_ref()?))
      .filter(|path| review_media::is_network_folder(path))
      .map(display_folder)
      .filter(|text| text.len() <= 4096 && review_media::network_folder(text).is_ok())
      .unwrap_or_default();
    self.folders.reset();
    let input = cx.new(|c| Field::address(previous, window, c));
    cx.subscribe_in(&input, window, |v, field, event, w, c| {
      if v.folders.address.as_ref().is_none_or(|a| &a.input != field) {
        return;
      }
      match event {
        Event::Change => {
          if let Some(address) = &mut v.folders.address {
            address.copied = false;
          }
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
    self.folders.address = Some(NetworkAddress {
      folder,
      input,
      copied: false,
    });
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
      let folder = review_media::network_folder(field.text())?;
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
      || "Network folder".to_owned(),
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
      // Keep the account scope visible on this computer even when
      // the field scrolls to the end of a long path.
      let (hint, help) = if let Ok(remote) = review_media::RemoteAddress::parse(field.text()) {
        let target = remote.credential_target();
        let service = remote.service().name();
        if remote.as_str().starts_with("webdav://") && !remote.is_loopback() {
          (
            column().child(strong("WebDAV · Anonymous", AMBER, 12.)),
            "Use webdavs:// for encrypted access or a private account.",
          )
        } else {
          let copy = icon(
            "copy-storage-scope",
            Icon::Copy,
            "Copy the address for Windows Credential Manager",
            address.copied,
          )
          .size(px(25.))
          .on_click(cx.listener(move |v, _, w, c| {
            if !v.offscreen
              && w.is_visible()
              && let Some(address) = &mut v.folders.address
            {
              c.write_to_clipboard(gpui::ClipboardItem::new_string(target.clone()));
              address.copied = true;
              c.notify();
            }
          }));
          let help = if remote.as_str().starts_with("sftp://") {
            if self.folders.error.is_some() {
              "Windows Credential Manager · Generic credential"
            } else {
              "Verify the server key in OpenSSH known_hosts first. Use a Windows generic credential for sign-in."
            }
          } else if remote.as_str().starts_with("smb-rs://") {
            "Add a generic credential with this address in Windows Credential Manager."
          } else if remote.as_str().starts_with("s3") {
            "For private buckets, use your access key ID and secret as a Windows generic credential."
          } else {
            "For private folders, add this address as a generic credential in Windows Credential Manager."
          };
          (
            column()
              .child(
                row()
                  .child(strong(service, MINT, 12.))
                  .child(space())
                  .when(address.copied, |s| s.child(txt("Copied", MINT, 11.)))
                  .child(self.trace_control("copy-storage-scope", div().child(copy))),
              )
              .child(detail(remote.credential_target())),
            help,
          )
        }
      } else if let Some((host, share)) =
        review_media::smb_folder(field.text())
          .ok()
          .and_then(|path| {
            use std::path::{Component, Prefix};
            let Component::Prefix(prefix) = path.components().next()? else {
              return None;
            };
            let Prefix::UNC(host, share) = prefix.kind() else {
              return None;
            };
            Some((
              host.to_string_lossy().into_owned(),
              share.to_string_lossy().into_owned(),
            ))
          })
      {
        (
          column()
            .child(detail(format!("Server   {host}")))
            .child(detail(format!("Share    {share}"))),
          "Windows handles sign-in. Leave passwords out of the address.",
        )
      } else {
        (
          column()
            .child(mono("smb://server/share", SOFT, 12.))
            .child(mono("smb-rs://server/share", SOFT, 12.))
            .child(mono("webdavs://server/folder", SOFT, 12.))
            .child(mono("s3://bucket/folder", SOFT, 12.))
            .child(mono("sftp://server/folder", SOFT, 12.)),
          "Enter a folder address without a username or password. Use smb-rs for a separate SMB account.",
        )
      };
      body = body
        .child(
          self.trace_control(
            "smb-address",
            row()
              .w_full()
              .h(px(32.))
              .px_2()
              .bg(rgb(BG))
              .rounded(px(5.))
              .border_1()
              .border_color(rgb(BLUE))
              .child(address.input.clone()),
          ),
        )
        .child(self.trace_control("smb-check", div().w_full().child(check)))
        .when_some(
          self
            .folders
            .error
            .as_ref()
            .or(self.folders.settings_error.as_ref()),
          |s, error| s.child(detail(error.clone()).text_color(rgb(AMBER))),
        )
        .child(hint)
        .child(detail(help));
    }
    column().flex_1().min_h_0().child(
      column()
        .id("network-details")
        .flex_1()
        .overflow_y_scroll()
        .child(body),
    )
  }
}
