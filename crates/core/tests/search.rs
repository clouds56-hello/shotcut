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
