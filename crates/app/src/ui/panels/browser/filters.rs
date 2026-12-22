//! Library choices stay next to the list. A small group of values replaces
//! the overview temporarily so the monitor and list keep their width.
use super::*;
use crate::library::{Score, Selection};
use review_core::{SourceOrder, SourceType, SourceUsage};

impl Drawer {
  fn label(self) -> &'static str {
    match self {
      Self::Closed | Self::Overview => "Filters",
      Self::Content => "Type",
      Self::Quality => "Image quality",
      Self::Camera => "Camera plan",
      Self::Usage => "Usage",
      Self::Order => "Sort by",
    }
  }
  fn key(self) -> &'static str {
    match self {
      Self::Closed | Self::Overview => "filters",
      Self::Content => "filter-type",
      Self::Quality => "filter-quality",
      Self::Camera => "filter-camera",
      Self::Usage => "filter-usage",
      Self::Order => "filter-sort",
    }
  }
}

#[derive(Clone, Copy, Debug)]
enum Choice {
  Content(Option<SourceType>),
  Quality(Score),
  Camera(Option<bool>),
  Usage(Option<SourceUsage>),
  Order(SourceOrder),
  Here(bool),
  Source,
}

impl Choice {
  fn value(self) -> String {
    match self {
      Self::Content(None) | Self::Camera(None) | Self::Usage(None) | Self::Quality(Score::Any) => {
        "Any"
      }
      Self::Content(Some(kind)) => match kind {
        SourceType::Video => "Video",
        SourceType::Frames => "PNG frames",
        SourceType::Image => "Image",
        SourceType::Audio => "Audio",
        SourceType::Title => "Title",
        SourceType::Animation => "Animation",
        SourceType::Geometry => "Model",
        SourceType::Lut3d => "3D LUT",
        SourceType::Scene2D => "Scene 2D",
        SourceType::Scene3D => "Scene 3D",
        SourceType::Shot => "Shot",
      },
      Self::Camera(Some(true)) => "Suggested",
      Self::Camera(Some(false)) => "None",
      Self::Quality(Score::Rated) => "Rated",
      Self::Quality(Score::Unrated) => "Unrated",
      Self::Quality(Score::AtLeast(q)) => return format!("{q}+"),
      Self::Usage(Some(SourceUsage::Unused)) => "Unused",
      Self::Usage(Some(SourceUsage::Used)) => "Used",
      Self::Usage(Some(SourceUsage::Repeated)) => "Repeated",
      Self::Order(order) => match order {
        SourceOrder::Relevance => "Best match",
        SourceOrder::Quality => "Quality",
        SourceOrder::Duration => "Longest",
        SourceOrder::Uses => "Most uses",
        SourceOrder::SourceTime => "Source time",
      },
      Self::Here(true) => "Sequence",
      Self::Here(false) => "Project",
      Self::Source => "All sources",
    }
    .into()
  }

  fn apply(self, mut s: Selection) -> Selection {
    match self {
      Self::Content(x) => s.content = x,
      Self::Camera(x) => s.camera = x,
      Self::Quality(x) => s.score = x,
      Self::Usage(x) => s.usage = x,
      Self::Order(x) => {
        s.order = x;
        s.automatic_order = false
      }
      Self::Here(x) => s.here = x,
      Self::Source => s.original(None),
    }
    s
  }
}

fn options(page: Drawer, scope: Scope) -> Vec<Choice> {
  let clips = scope == Scope::Clips;
  use Choice::*;
  use SourceType::*;
  match page {
    Drawer::Content if scope == Scope::Scenes => {
      vec![
        Content(None),
        Content(Some(Scene2D)),
        Content(Some(Scene3D)),
      ]
    }
    Drawer::Content => {
      let mut items = vec![
        Content(None),
        Content(Some(Video)),
        Content(Some(Image)),
        Content(Some(Audio)),
        Content(Some(Title)),
      ];
      if clips {
        items.push(Content(Some(Shot)))
      } else {
        items.extend([Animation, Geometry, Lut3d].map(|kind| Content(Some(kind))));
      }
      items.push(Content(Some(Frames)));
      items
    }
    Drawer::Quality => vec![
      Quality(Score::Any),
      Quality(Score::Unrated),
      Quality(Score::Rated),
      Quality(Score::AtLeast(70)),
      Quality(Score::AtLeast(80)),
      Quality(Score::AtLeast(90)),
    ],
    Drawer::Camera => vec![Camera(None), Camera(Some(true)), Camera(Some(false))],
    Drawer::Usage => vec![
      Usage(None),
      Usage(Some(SourceUsage::Unused)),
      Usage(Some(SourceUsage::Used)),
      Usage(Some(SourceUsage::Repeated)),
    ],
    Drawer::Order => {
      let mut items = vec![
        Order(SourceOrder::Relevance),
        Order(SourceOrder::Duration),
        Order(SourceOrder::Uses),
      ];
      if clips {
        items.extend([Order(SourceOrder::Quality), Order(SourceOrder::SourceTime)])
      }
      items
    }
    _ => vec![],
  }
}

impl Review {
  fn choose(&mut self, choice: Choice, next: Drawer, cx: &mut Context<Self>) {
    let scope = self.model.scope;
    let group = self.library.group_mut(scope);
    group.drawer = next;
    let selection = choice.apply(group.selection.clone());
    self.library.refine(scope, selection);
    self.thumbnails(None);
    cx.notify();
  }

  pub(super) fn filter_button(&self, width: f32, cx: &mut Context<Self>) -> Div {
    let group = self.library.group(self.model.scope);
    let open = self.library.page == BrowserPage::Collections && group.drawer != Drawer::Closed;
    let button = icon(
      "filters",
      Icon::Filter,
      if open {
        "Close library filters"
      } else {
        "Filter and sort library"
      },
      open || group.selection.active(),
    )
    .size(px(if width < 210. { 23. } else { 26. }))
    .on_click(cx.listener(move |v, _, _, c| {
      if v.library.page != BrowserPage::Collections {
        v.library.page = BrowserPage::Collections;
        v.thumbnails(None);
      }
      v.library.group_mut(v.model.scope).drawer = if open {
        Drawer::Closed
      } else {
        Drawer::Overview
      };
      c.notify()
    }));
    self.trace_control("filters", div().flex_none().child(button))
  }

  fn reset_filters(&self, cx: &mut Context<Self>) -> Div {
    let control = icon(
      "filter-reset",
      Icon::Reset,
      "Reset filters and sorting",
      false,
    )
    .size(px(22.))
    .on_click(cx.listener(move |v, _, _, c| {
      let scope = v.model.scope;
      v.library.group_mut(scope).drawer = Drawer::Closed;
      v.library.refine(scope, Selection::default());
      v.thumbnails(None);
      c.notify()
    }));
    self.trace_control("filter-reset", div().flex_none().child(control))
  }

  fn filter_row(&self, page: Drawer, value: Choice, cx: &mut Context<Self>) -> Div {
    let label = value.value();
    let active = !matches!(
      value,
      Choice::Order(SourceOrder::Relevance)
        | Choice::Content(None)
        | Choice::Usage(None)
        | Choice::Camera(None)
        | Choice::Quality(Score::Any)
    );
    let control = clickable(page.key(), format!("{} · {}", page.label(), label))
      .h(px(25.))
      .px_1()
      .rounded(px(4.))
      .gap_1()
      .hover(|s| s.bg(rgb(HOVER)))
      .child(txt(page.label(), SOFT, 11.).flex_none())
      .child(space())
      .child(strong(label, if active { MINT } else { TEXT }, 11.))
      .child(Icon::Arrow.draw(DIM, 11.))
      .on_click(cx.listener(move |v, _, _, c| {
        v.library.group_mut(v.model.scope).drawer = page;
        c.notify()
      }));
    self.trace_control(page.key(), column().flex_none().child(control))
  }

  fn choice_button(&self, key: String, choice: Choice, cx: &mut Context<Self>) -> Div {
    let group = self.library.group(self.model.scope);
    let selected = match choice {
      Choice::Order(x) => group.selection.order == x,
      _ => choice.apply(group.selection.clone()) == group.selection,
    };
    let label = choice.value();
    let action = match choice {
      Choice::Here(true) => format!(
        "Count uses in {}",
        self
          .model
          .sequence
          .as_ref()
          .map(|id| self.model.label(id))
          .unwrap_or_else(|| "current sequence".into())
      ),
      Choice::Here(false) => "Count uses across the project".to_owned(),
      Choice::Quality(Score::AtLeast(q)) => format!("Image quality of at least {q} out of 100"),
      Choice::Source => "Include other sources".into(),
      _ => format!("{} · {label}", group.drawer.label()),
    };
    let button = clickable(SharedString::from(key.clone()), action)
      .justify_center()
      .h(px(24.))
      .bg(rgb(if selected { SELECTED } else { RAISED }))
      .rounded(px(4.))
      .hover(|h| h.bg(rgb(HOVER)))
      .child(strong(label, if selected { MINT } else { TEXT }, 11.))
      .on_click(cx.listener(move |v, _, _, c| v.choose(choice, Drawer::Overview, c)));
    self.trace_control(key, column().flex_1().child(button))
  }

  fn score_stepper(&self, score: Score, cx: &mut Context<Self>) -> Div {
    let q = match score {
      Score::AtLeast(q) => q,
      _ => 80,
    };
    let step = |inc: bool, cx: &mut Context<Self>| {
      let (key, glyph, label) = if inc {
        ("score-up", Icon::Plus, "Raise the minimum score")
      } else {
        ("score-down", Icon::Minus, "Lower the minimum score")
      };
      let value = if inc {
        (q + 1).min(100)
      } else {
        q.saturating_sub(1)
      };
      let b = icon(key, glyph, label, false)
        .size(px(23.))
        .when(value == q, |el| el.opacity(0.35).cursor_default())
        .when(value != q, |el| {
          el.on_click(cx.listener(move |v, _, _, c| {
            v.choose(Choice::Quality(Score::AtLeast(value)), Drawer::Quality, c)
          }))
        });
      self.trace_control(key, div().flex_none().child(b))
    };
    row()
      .gap_1()
      .child(step(false, cx))
      .child(self.choice_button("score-min".into(), Choice::Quality(Score::AtLeast(q)), cx))
      .child(step(true, cx))
  }

  pub(super) fn library_filters(&self, width: f32, cx: &mut Context<Self>) -> Option<Div> {
    let scope = self.model.scope;
    let clips = scope == Scope::Clips;
    let group = self.library.group(scope);
    let s = &group.selection;
    let page = group.drawer;
    let mut body = column()
      .flex_none()
      .px(px(7.))
      .pb_1()
      .bg(rgb(HEADER))
      .border_b_1()
      .border_color(rgb(EDGE));
    if page == Drawer::Closed {
      if !s.active() {
        return None;
      }
      let mut labels = vec![];
      if let Some(id) = s.source.as_ref() {
        labels.push(self.model.label(id))
      }
      if s.usage.is_some() {
        labels.push(Choice::Usage(s.usage).value())
      }
      if s.here {
        labels.push(
          self
            .model
            .sequence
            .as_ref()
            .map(|id| self.model.label(id))
            .unwrap_or_else(|| "Sequence".into()),
        )
      }
      if s.score != Score::Any {
        labels.push(format!("Q {}", Choice::Quality(s.score).value()))
      }
      if s.camera.is_some() {
        labels.push(format!("Camera · {}", Choice::Camera(s.camera).value()))
      }
      if s.content.is_some() {
        labels.push(Choice::Content(s.content).value())
      }
      if s.order != SourceOrder::Relevance {
        labels.push(Choice::Order(s.order).value())
      }
      let summary = labels.join(" · ");
      let label = clickable("filter-summary", format!("Adjust filters · {summary}"))
        .h(px(25.))
        .min_w_0()
        .flex_1()
        .child(txt(summary, MINT, 11.))
        .on_click(cx.listener(|v, _, _, c| {
          v.library.group_mut(v.model.scope).drawer = Drawer::Overview;
          c.notify()
        }));
      return Some(
        body
          .pt_1()
          .child(row().gap_1().child(label).child(self.reset_filters(cx))),
      );
    }
    let mut heading = row().h(px(29.)).gap_1();
    if page != Drawer::Overview {
      let back = icon("filters-back", Icon::Back, "All filters", false)
        .size(px(22.))
        .on_click(cx.listener(|v, _, _, c| {
          v.library.group_mut(v.model.scope).drawer = Drawer::Overview;
          c.notify()
        }));
      heading = heading.child(self.trace_control("filters-back", div().flex_none().child(back)));
    }
    heading = heading
      .child(strong(page.label(), TEXT, 11.5))
      .child(space())
      .child(mono(
        self.collection_count(self.model.scope).label(76.),
        MINT,
        11.,
      ));
    if s.active() {
      heading = heading.child(self.reset_filters(cx))
    }
    body = body.child(heading);
    if page == Drawer::Overview {
      if scope != Scope::Shots {
        body = body.child(self.filter_row(Drawer::Content, Choice::Content(s.content), cx));
      }
      if clips {
        body = body
          .child(self.filter_row(Drawer::Quality, Choice::Quality(s.score), cx))
          .child(self.filter_row(Drawer::Camera, Choice::Camera(s.camera), cx));
      }
      body = body.child(self.filter_row(Drawer::Usage, Choice::Usage(s.usage), cx));
      if s.counts() && (self.model.sequence.is_some() || s.here) {
        body = body.child(
          row()
            .gap_1()
            .child(self.choice_button("usage-project".into(), Choice::Here(false), cx))
            .child(self.choice_button("usage-here".into(), Choice::Here(true), cx)),
        );
      }
      body = body.child(self.filter_row(Drawer::Order, Choice::Order(s.order), cx));
      if let Some(id) = &s.source {
        body = body.child(
          row()
            .gap_1()
            .child(txt(self.model.label(id), MINT, 11.).flex_1())
            .child(self.choice_button("all-sources".into(), Choice::Source, cx)),
        )
      }
    } else {
      let columns = if width > 245. && page == Drawer::Quality {
        3
      } else {
        2
      };
      for (n, choices) in options(page, scope).chunks(columns).enumerate() {
        let mut line = row().gap_1().pb_1();
        for (i, choice) in choices.iter().enumerate() {
          let key = format!("{}-{}", page.key(), n * columns + i);
          line = line.child(self.choice_button(key, *choice, cx));
        }
        if choices.len() < columns {
          line = line.child(space())
        }
        body = body.child(line)
      }
      if page == Drawer::Quality {
        body = body.child(self.score_stepper(s.score, cx))
      }
    }
    Some(body)
  }
}
