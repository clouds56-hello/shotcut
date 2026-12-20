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
