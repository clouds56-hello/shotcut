//! A look is an ordinary, editable named grade. Choosing the destination
//! or opening this palette never writes to the working file.
use super::*;
use crate::{review::color::GradePage, versions::Write};
use review_core::{Edit, Effect, GradeTarget, Lookup};

struct Look {
  name: &'static str,
  key: &'static str,
  page: GradePage,
  grade: Grade,
  color: u32,
}

fn looks() -> [Look; 10] {
  use GradePage::*;
  let make = |name, key, page, color, grade| Look {
    name,
    key,
    page,
    grade,
    color,
  };
  [
    make("Correction", "grade", Tone, MINT, Grade::default()),
    make(
      "Warm",
      "warm",
      Tone,
      AMBER,
      Grade {
        temperature: 0.58,
        tint: 0.06,
        saturation: 1.06,
        ..Default::default()
      },
    ),
    make(
      "Cool",
      "cool",
      Tone,
      BLUE,
      Grade {
        temperature: -0.55,
        tint: -0.06,
        saturation: 0.95,
        ..Default::default()
      },
    ),
    make(
      "Mono",
      "mono",
      Tone,
      TEXT,
      Grade {
        saturation: 0.,
        contrast: 1.12,
        ..Default::default()
      },
    ),
    make(
      "Matte",
      "matte",
      Tone,
      0xbda9cb,
      Grade {
        space: GradeSpace::Display,
        shadows: 0.35,
        highlights: -0.22,
        saturation: 0.87,
        ..Default::default()
      },
    ),
    make(
      "Punch",
      "punch",
      Tone,
      0xf29b83,
      Grade {
        space: GradeSpace::Display,
        contrast: 1.16,
        pivot: 0.45,
        saturation: 1.16,
        ..Default::default()
      },
    ),
    make(
      "Glow",
      "glow",
      Filters,
      0xf7e09b,
      Grade {
        glow: 0.55,
        ..Default::default()
      },
    ),
    make(
      "Vignette",
      "vignette",
      Filters,
      0x8796ab,
      Grade {
        vignette: 0.65,
        ..Default::default()
      },
    ),
    make(
      "Sharpen",
      "sharpen",
      Filters,
      MINT,
      Grade {
        sharpen: 0.45,
        ..Default::default()
      },
    ),
    make(
      "Grain",
      "grain",
      Filters,
      0xc4b299,
      Grade {
        grain: 0.4,
        ..Default::default()
      },
    ),
  ]
}

impl Review {
  pub(super) fn shared_grade_note(&self, owner: &Id) -> Div {
    match self.library.uses(owner).project {
      Some(n) if n > 1 => txt(
        format!("Shared shot · Edits affect all {n} uses"),
        AMBER,
        11.,
      ),
      None => txt("Shot edits affect every use", SOFT, 11.),
      _ => div(),
    }
  }

  pub(super) fn look_tools(&self, cx: &mut Context<Self>) -> (Div, Div) {
    let frame = self.color_frame();
    let wait = self.color_wait();
    let mut bar = row().h(px(28.)).gap(px(3.)).flex_none();
    let mut selected = None;
    for (name, key, owner) in [
      ("Shot", "add-shot", frame.shot.as_ref()),
      ("Sequence", "add-sequence", frame.sequence.as_ref()),
    ] {
      let Some(owner) = owner else { continue };
      let active = self.adding_grade.as_ref() == Some(owner);
      if active {
        selected = Some(owner);
      }
      let next = (!active).then(|| owner.clone());
      let label = format!(
        "Add a grade or filter to {} · {}",
        name,
        self.model.label(owner)
      );
      let pick = clickable(key, label)
        .h(px(24.))
        .rounded(px(4.))
        .gap(px(2.))
        .px(px(4.))
        .bg(rgb(if active { SELECTED } else { RAISED }))
        .child(if active { Icon::Close } else { Icon::Plus }.draw(MINT, 13.))
        .child(strong(name, if active { MINT } else { TEXT }, 11.))
        .when(wait.is_some() && !active, |b| {
          b.opacity(0.5).cursor_default()
        })
        .when(wait.is_none() || active, |b| {
          b.hover(|s| s.bg(rgb(HOVER)))
            .on_click(cx.listener(move |v, _, _, c| {
              v.adding_grade = next.clone();
              if next.is_some() {
                v.detail_scroll().handle.set_offset(point(px(0.), px(0.)));
              }
              c.notify();
            }))
        });
      bar = bar.child(self.trace_control(key, div().flex_none().child(pick)));
    }
    bar = bar.child(space());
    if self.model.reference.is_none() {
      bar = bar
        .child(self.history_step(Write::Undo, cx))
        .child(self.history_step(Write::Redo, cx));
    }
    let mut body = column().flex_none().gap_1();
    if self.versions.error.is_some() || wait.is_some() || selected.is_some() {
      body = section().gap_1();
    }
    if let Some(error) = &self.versions.error {
      body = body.child(detail(error.clone()).text_color(rgb(AMBER)));
    } else if let Some(message) = wait {
      body = body.child(detail(message));
    }
    if let Some(owner) = selected.filter(|_| wait.is_none()) {
      body = body.child(strong(
        format!("Add to {}", self.model.label(owner)),
        TEXT,
        12.,
      ));
      if frame.shot.as_ref() == Some(owner) {
        body = body.child(self.shared_grade_note(owner));
      }
      let presets = looks();
      for pair in presets.chunks(2) {
        let mut line = row().gap_1().flex_none();
        for look in pair {
          let label = format!("Add {} to {}", look.name, self.model.label(owner));
          let key = format!("look-{}", look.key);
          let owner = owner.clone();
          let grade = look.grade.clone();
          let (base, page) = (look.key, look.page);
          let picture = frame.clone();
          let control = clickable(SharedString::from(key.clone()), label)
            .rounded(px(4.))
            .w_full()
            .h(px(26.))
            .px(px(6.))
            .gap_1()
            .bg(rgb(RAISED))
            .hover(|b| b.bg(rgb(HOVER)))
            .child(Icon::Color.draw(look.color, 14.))
            .child(strong(look.name, TEXT, 11.))
            .on_click(cx.listener(move |v, _, _, c| {
              v.insert_look(&picture, &owner, base, grade.clone(), page, c);
            }));
          line = line.child(self.trace_control(key, div().flex_1().min_w_0().child(control)));
        }
        body = body.child(line);
      }
      let mut tables = self.grade_tables().peekable();
      if tables.peek().is_some() {
        body = body.child(strong("Imported LUTs", SOFT, 11.));
      }
      for (source, name) in tables {
        let grade = Grade {
          lut: Some(Lookup {
            source: source.clone(),
            space: TableSpace::Srgb,
            amount: 1.,
          }),
          ..Default::default()
        };
        let owner = owner.clone();
        let picture = frame.clone();
        let key = format!("look-table-{source}");
        let control = clickable(
          SharedString::from(key.clone()),
          format!("Add {name} · {source}"),
        )
        .rounded(px(4.))
        .w_full()
        .h(px(25.))
        .gap_1()
        .hover(|b| b.bg(rgb(HOVER)))
        .child(Icon::Plus.draw(MINT, 14.))
        .child(txt(name.to_owned(), TEXT, 12.))
        .on_click(cx.listener(move |v, _, _, c| {
          v.insert_look(
            &picture,
            &owner,
            "table",
            grade.clone(),
            GradePage::Table,
            c,
          );
        }));
        body = body.child(self.trace_control(key, div().w_full().child(control)));
      }
    }
    (bar, body)
  }

  pub(super) fn grade_tables(&self) -> impl Iterator<Item = (&Id, &str)> {
    self.model.project.entries().filter_map(|(id, e)| {
      matches!(&e.object, Object::Media(m) if matches!(m.media, MediaKind::Lut3d {..}))
        .then_some((id, e.name.as_str()))
    })
  }

  fn insert_look(
    &mut self,
    frame: &crate::review::color::ColorFrame,
    owner: &Id,
    base: &str,
    grade: Grade,
    page: GradePage,
    cx: &mut Context<Self>,
  ) {
    let Ok(entry) = self.model.project.get(owner) else {
      return;
    };
    let post = entry.object.post();
    let Some(pass) = (1..=post.len() + 1).find_map(|i| {
      let name = if i == 1 {
        base.to_owned()
      } else {
        format!("{base}-{i}")
      };
      let id = name.parse().ok()?;
      (entry.object.grade(&id).is_none() && entry.object.layer(&id).is_none()).then_some(id)
    }) else {
      return;
    };
    let edit = Edit::InsertPost {
      id: owner.clone(),
      index: post.len(),
      effect: Box::new(Effect::Grade {
        id: pass.clone(),
        grade: Box::new(grade),
      }),
    };
    self.edit_color(
      frame,
      vec![edit],
      Some((
        GradeTarget {
          owner: owner.clone(),
          pass,
        },
        page,
      )),
      cx,
    );
  }
}
