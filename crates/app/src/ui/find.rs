use super::field::{Event, Field};
use super::*;

impl Review {
  fn query(&self) -> &str {
    if self.files.open {
      &self.files.query
    } else {
      &self.library.query
    }
  }

  pub fn apply_query(&mut self, query: String) {
    if self.files.open {
      self.files.search(&self.model.project, query);
    } else {
      if self.library.query != query {
        self.library.chose(self.model.scope);
      }
      self.library.search(query);
      self.thumbnails(None);
    }
  }

  pub fn finish_find(&mut self, clear: bool, window: &mut Window, cx: &mut Context<Self>) {
    self.find = None;
    if clear {
      self.apply_query(String::new());
    }
    if let Some(handle) = &self.focus {
      window.focus(handle, cx);
    }
    cx.notify();
  }

  fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.reveal_editor();
    self.show_library = true;
    if !self.files.open && self.library.page != BrowserPage::Collections {
      self.library.page = BrowserPage::Collections;
      self.thumbnails(None);
    }
    self.sequence_menu = false;
    let query = self.query().to_owned();
    let label = if self.files.open {
      "File or folder"
    } else {
      "Name, path or note"
    };
    let field = cx.new(|cx| Field::new(query, label, window, cx));
    cx.subscribe_in(&field, window, |v, field, event, w, c| {
      if v.find.as_ref() != Some(field) {
        return;
      }
      match event {
        Event::Change => v.apply_query(field.read(c).text().to_owned()),
        Event::Cancel => v.finish_find(true, w, c),
        Event::Submit => v.finish_find(false, w, c),
        // Keep the layout stable until the pending click has hit its row.
        Event::Blur => {
          if let Some(focus) = &v.focus {
            w.focus(focus, c);
          }
        }
      }
      c.notify();
    })
    .detach();
    self.find = Some(field);
    cx.notify();
  }

  pub(super) fn find_key(
    &mut self,
    key: &str,
    cmd: bool,
    w: &mut Window,
    c: &mut Context<Self>,
  ) -> bool {
    if self.files.open && self.folders.open && self.show_library {
      if cmd && key == "f" {
        if self.folders.progress().is_some()
          || self.folders.proposal.is_some()
          || self.folders.forget.is_some()
        {
          return true;
        }
        self.folders.open = false;
      } else {
        return false;
      }
    }
    if cmd && key == "f" {
      self.open_find(w, c);
      w.prevent_default();
      return true;
    }
    if self
      .find
      .as_ref()
      .is_some_and(|f| f.read(c).focus.is_focused(w))
    {
      return true;
    }
    if self.showing_frame_inputs() || self.showing_order().is_some() {
      return false;
    }
    if !cmd && key == "escape" && self.show_library && !self.files.open {
      use crate::library::Drawer;
      let page = &mut self.library.group_mut(self.model.scope).drawer;
      if *page != Drawer::Closed {
        *page = if *page == Drawer::Overview {
          Drawer::Closed
        } else {
          Drawer::Overview
        };
        c.notify();
        return true;
      }
    }
    if !cmd
      && key == "escape"
      && self.show_library
      && (self.find.is_some() || !self.query().is_empty())
    {
      self.finish_find(true, w, c);
      return true;
    }
    false
  }

  pub(super) fn find_button(&self, cx: &mut Context<Self>) -> Stateful<Div> {
    let open = self.find.is_some() || !self.query().is_empty();
    icon("find", Icon::Find, "Find in library    ⌘F", open)
      .size(px(26.))
      .on_click(cx.listener(|v, _, w, c| v.open_find(w, c)))
  }

  pub(super) fn find_bar(&self, cx: &mut Context<Self>) -> Option<Div> {
    let query = self.query();
    if self.find.is_none() && query.is_empty() {
      return None;
    }
    let mut line = row()
      .h(px(29.))
      .w_full()
      .min_w_0()
      .rounded(px(5.))
      .pl_2()
      .pr(px(2.))
      .gap_1()
      .bg(rgb(DARK))
      .border_1()
      .border_color(rgb(if self.find.is_some() { MINT } else { EDGE }));
    if let Some(field) = &self.find {
      line = line.child(field.clone());
    } else {
      line = line.child(
        clickable("refine", format!("Refine search · {query}    ⌘F"))
          .flex_1()
          .min_w_0()
          .cursor_text()
          .child(txt(query.to_owned(), TEXT, 12.))
          .on_click(cx.listener(|v, _, w, c| v.open_find(w, c))),
      );
    }
    let clear = icon("clear-query", Icon::Close, "Clear search    Esc", false)
      .size(px(22.))
      .on_click(cx.listener(|v, _, w, c| v.finish_find(true, w, c)));
    Some(row().flex_none().h(px(39.)).px_2().child(line.child(clear)))
  }
}
