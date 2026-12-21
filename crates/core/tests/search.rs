use review_core::{Project, SearchTerms, SourceIndex, Time};
use serde_json::json;

#[test]
fn follow_a_note_to_its_clip_across_two_cards_with_identical_file_names() {
  let time = |ticks| json!({"ticks":ticks,"scale":1});
  let card = |letter: &str| json!({"name":"Summit","object":{"kind":"media","path":format!("Card {letter}/CAFE\u{301}/A001.mov"),"media":{"kind":"video","size":{"width":1920,"height":1080},"duration":time(20)}}});
  let word = "\u{6ed1}\u{96ea}";
  let project: Project = serde_json::from_value(json!({"objects":{
    "a":card("A"),"b":card("B"),
    "turn":{"name":"Close shot","object":{"kind":"clip","source":"b","span":{"start":time(10),"duration":time(9)},"description":"Steep descent","moments":[
      {"at":time(6),"text":"a late turn"},{"at":time(1),"text":format!("First turn {word}")},{"at":time(4),"text":"Jump"}
    ]}}
  }})).unwrap();
  let index = SourceIndex::new(&project);
  let search = |query: &str| {
    index
      .find(&SearchTerms::new(query))
      .map(|hit| (hit.id.as_str().to_owned(), hit.at))
      .collect::<Vec<_>>()
  };
  assert_eq!(
    search("summit   b/caf\u{e9} A00"),
    [("b".into(), None), ("turn".into(), None)]
  );
  assert_eq!(search("a001.MOV").len(), 3);
  assert_eq!(search("descent A001 turn"), [("turn".into(), None)]);
  assert_eq!(
    search(&format!("cLoSE {word} FIRST")),
    [("turn".into(), Some(Time::seconds(1)))]
  );
  assert_eq!(
    search("late turn"),
    [("turn".into(), Some(Time::seconds(6)))]
  );
  assert!(search("late jump").is_empty());
  assert_eq!(search("   ").len(), 3);
}

#[test]
fn a_named_asset_precedes_the_scene_and_each_match_identifies_one_input() {
  let size = json!({"width":128,"height":64});
  let d = Time::seconds(3);
  let layer = |id: &str, source: &str| {
    json!({
      "id":id,"source":source,"transform":{"width":5,"height":5,"depth":5},
      "span":{"start":Time::seconds(1),"duration":Time::seconds(2)}
    })
  };
  let project: Project = serde_json::from_value(json!({"objects":{
    "roof":{"name":"Gable end","object":{"kind":"geometry","shape":"panel"}},
    "pillar":{"name":"Tower","object":{"kind":"geometry","shape":"box"}},
    "set":{"name":"Lodge","object":{"kind":"scene_3d","size":size,"duration":d,"layers":[
      layer("peak","roof"),layer("support","pillar")
    ]}}
  }}))
  .unwrap();
  let index = SourceIndex::new(&project);
  let query = SearchTerms::new("3D gable");
  let found = index.find(&query).collect::<Vec<_>>();
  assert_eq!(found.len(), 2);
  assert_eq!(found[0].id.as_str(), "roof");
  assert!(found[0].matched.is_none());
  assert_eq!(found[1].id.as_str(), "set");
  assert_eq!(
    serde_json::to_value(found[1].matched).unwrap(),
    json!({"kind":"layer","source":"roof","layer":"peak","at":Time::seconds(1)})
  );
  assert_eq!(index.find(&SearchTerms::new("support peak")).count(), 0);
  assert_eq!(index.find(&SearchTerms::new("gable pillar")).count(), 0);
  assert_eq!(index.find(&SearchTerms::new("lodge peak roof")).count(), 1);
  assert_eq!(
    index
      .find(&SearchTerms::default())
      .next()
      .unwrap()
      .id
      .as_str(),
    "set"
  );
}

#[test]
fn four_disjoint_collections_include_nested_unused_and_repeated_shots() {
  use review_core::{SourceFilter, SourceOrder, SourceScope, SourceType, SourceUsage};
  use std::collections::BTreeSet;
  let size = json!({"width":320,"height":180});
  let d = Time::seconds(3);
  let scene = |name: &str, source: &str| {
    json!({"name":name,"object":{"kind":"scene_2d","size":size,"duration":d,
     "layers":[{"id":"pane","source":source,"span":{"start":Time::ZERO,"duration":d},"transform":{"width":320,"height":180}}]}})
  };
  let shot = |name: &str, source: &str| json!({"name":name,"object":{"kind":"shot","size":size,"duration":d,"source":source}});
  let project:Project=serde_json::from_value(json!({"objects":{
    "paper":{"name":"Background","object":{"kind":"media","path":"drawing.png","media":{"kind":"image","size":size}}},
    "stage":scene("Market","paper"),"inner":shot("Close","stage"),
    "insert":{"name":"Replay","object":{"kind":"clip","source":"inner","span":{"start":Time::ZERO,"duration":d}}},
    "screen":scene("Window","insert"),"view":shot("Through glass","screen"),"extra":shot("Close","paper"),
    "film":{"name":"Edit","object":{"kind":"sequence","size":size,"frame_duration":Time::millis(40),
      "shots":[{"id":"a","shot":"view"},{"id":"b","shot":"view"}]}}
  }})).unwrap();
  let index = SourceIndex::new(&project);
  let counts = project.source_uses(None).unwrap();
  let terms = SearchTerms::default();
  let mut ids = BTreeSet::new();
  for (scope, expected) in [
    (SourceScope::Assets, vec!["paper"]),
    (SourceScope::Clips, vec!["insert"]),
    (SourceScope::Scenes, vec!["screen", "stage"]),
    (SourceScope::Shots, vec!["extra", "inner", "view"]),
  ] {
    let rows = index
      .select(
        &terms,
        &SourceFilter {
          scope: Some(scope),
          ..Default::default()
        },
        SourceOrder::Relevance,
        Some(&counts),
      )
      .unwrap();
    let mut names = Vec::new();
    for item in rows {
      assert!(ids.insert(item.id));
      assert_eq!(item.scope, scope);
      assert_eq!(
        item.uses,
        Some(if item.id.as_str() == "extra" { 0 } else { 2 })
      );
      assert_eq!(
        item.uses.unwrap(),
        project.occurrences(item.id).unwrap().len()
      );
      if scope == SourceScope::Clips {
        assert_eq!(item.facts.content, SourceType::Shot);
      }
      names.push(item.id.as_str());
    }
    names.sort_unstable();
    assert_eq!(names, expected);
  }
  assert_eq!(ids.len(), project.entries().count() - 1);
  let unused = index
    .select(
      &terms,
      &SourceFilter {
        scope: Some(SourceScope::Shots),
        usage: Some(SourceUsage::Unused),
        ..Default::default()
      },
      SourceOrder::Uses,
      Some(&counts),
    )
    .unwrap();
  assert_eq!(unused.len(), 1);
  assert_eq!(unused[0].id.as_str(), "extra");
  assert_eq!(unused[0].source.unwrap().as_str(), "paper");
  let shot = index
    .find(&SearchTerms::new("market close"))
    .next()
    .unwrap();
  assert_eq!(shot.id.as_str(), "inner");
  assert_eq!(shot.facts.duration, Some(d));
  let seq = "film".parse().unwrap();
  assert_eq!(project.shot_position(&seq, &"b".parse().unwrap()), Some(1));
  assert_eq!(project.shot_position(&seq, &"gone".parse().unwrap()), None);
}
