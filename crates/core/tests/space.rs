use review_core::*;
use serde_json::{Value, json};

fn id(s: &str) -> Id {
  s.parse().unwrap()
}
fn edits(items: Value) -> Vec<Edit> {
  serde_json::from_value(items).unwrap()
}

fn setup() -> Project {
  let size = json!({"width":800,"height":500});
  let d = Time::seconds(4);
  let full = json!({"start":Time::ZERO,"duration":d});
  Project::default().edit(&edits(json!([
    {"op":"create","id":"solid","name":"Enclosure","object":{"kind":"geometry","shape":"box"}},
    {"op":"create","id":"video","name":"Ridge","object":{"kind":"media","path":"ridge.mov","media":{"kind":"video","size":size,"duration":Time::seconds(10),"has_audio":false}}},
    {"op":"create","id":"logo","name":"Lift","object":{"kind":"clip","source":"video","span":{"start":Time::seconds(2),"duration":Time::seconds(7)}}},
    {"op":"create","id":"space","name":"Platform","object":{"kind":"scene_3d","size":size,"duration":d,
      "layers":[
       {"id":"base","source":"solid","span":full,"offset":Time::seconds(1),"material":{"texture":"logo","albedo":[0.6,0.8,1.0]},
        "transform":{"width":180,"height":240,"depth":100,"x":90,"y":10,"z":120,"pitch":8,"rotation":12},
        "motion":{"kind":"inline","animation":{"duration":d,"channels":[{"property":"yaw","keys":[{"at":Time::ZERO,"value":0},{"at":d,"value":120}]}]}}},
       {"id":"lamp","source":"solid","span":full,"transform":{"x":15,"z":10,"pitch":-22,"yaw":14,"rotation":-10,"width":40,"height":35,"depth":50}}
      ],
      "rig":{"constraints":[{"kind":"parent","layer":"lamp","target":{"layer":"base","uv":[0.5,0],"depth":1}}]},
      "lighting":{"ambient":[0.1,0.1,0.2],"lights":[{"id":"rim","color":[0.7,0.8,1.0],"source":{"kind":"point","position":[150,220,-300],"radius":240}}]}}},
    {"op":"create","id":"take","name":"Across the platform","object":{"kind":"shot","size":size,"duration":Time::seconds(3),"offset":Time::seconds(1),"source":"space",
      "camera":{"pitch":23,"yaw":-34,"roll":-9,"projection":{"kind":"perspective","distance":760},"lens":{"aperture":60,"focus_distance":760}},
      "tracking":{"target":{"layer":"base","depth":1},"screen":[0.66,0.43]},
      "focus_target":{"layer":"lamp","depth":1}}},
    {"op":"create","id":"film","name":"Arrival","object":{"kind":"sequence","size":size,"frame_duration":{"ticks":1,"scale":24},"shots":[{"id":"start","shot":"take"}]}}
  ]))).unwrap()
}

fn close(a: f64, b: f64) {
  assert!((a - b).abs() < 1e-8, "{a} differs from {b}");
}

#[test]
fn tracking_and_focus_use_the_oriented_anchor_on_the_correct_trimmed_frame() {
  let p = setup();
  let data = serde_json::to_vec(&p).unwrap();
  let p2: Project = serde_json::from_slice(&data).unwrap();
  assert_eq!(p, p2);
  for n in [0, 1, 2, 0] {
    let at = Time::seconds(n);
    let frame = p.frame(&id("film"), at).unwrap();
    let pic = &frame.picture;
    let cam = pic.camera;
    let pose = p.scene_pose(&id("space"), Time::seconds(n + 1)).unwrap();
    let base = pose.get(&id("base")).unwrap().world;
    let lamp = pose.get(&id("lamp")).unwrap();
    close(base.yaw, (n + 1) as f64 * 30.);
    let target = base.point3([0.5, 0.5, 1.]);
    let front = lamp.world.point3([0.5, 0.5, 1.]);
    let [u, v] = cam.project(target, pic.content.size(), pic.size).unwrap();
    close(u, 0.66);
    close(v, 0.43);
    close(cam.lens.unwrap().focus_distance, 760. - cam.local(front)[2]);
    let hinge = base.point3([0.5, 0., 1.]);
    let parent_axes = base.axes();
    let corner = lamp.animated.point3([1., 0., 1.]);
    let actual = lamp.world.point3([1., 0., 1.]);
    for i in 0..3 {
      close(cam.world(cam.local(target))[i], target[i]);
      close(
        actual[i],
        hinge[i]
          + corner[0] * parent_axes[0][i] / base.width
          + corner[1] * parent_axes[1][i] / base.height
          + corner[2] * parent_axes[2][i] / base.depth,
      );
    }
    let samples = frame.sources();
    assert_eq!(samples.len(), 1);
    assert_eq!(samples[0].at, Time::seconds(n + 4));
    assert_eq!(samples[0].media, id("video"));
    assert_eq!(samples[0].clip.as_ref(), Some(&id("logo")));
  }
  let runs = p.occurrences(&id("video")).unwrap();
  assert_eq!(runs.len(), 1);
  assert_eq!(runs[0].layers, vec![id("base")]);
  assert_eq!(runs[0].offset, Time::seconds(4));
  assert_eq!(p.occurrences(&id("solid")).unwrap().len(), 2);
  assert_eq!(p.affected_by([id("video")]).len(), 5);
}

#[test]
fn a_still_inside_a_film_on_two_solids_follows_each_material_clock() -> Result<(), Error> {
  let size = json!({"width":64,"height":32});
  let t = Time::seconds;
  let paint = id("paint");
  let p = setup().edit(&edits(json!([
    {"op":"create","id":"paint","name":"Stripe","object":{
      "kind":"media","media":{"kind":"image","size":size},"path":"paint.png"}},
    {"op":"create","id":"finish","name":"Moving highlight","object":{
      "kind":"scene_2d","size":size,"duration":t(3),"layers":[
        {"id":"glint","source":"paint","span":{"start":t(0),"duration":t(3)},
          "transform":{"width":64,"height":32},
          "motion":{"kind":"inline","animation":{"duration":t(3),"channels":[
            {"property":"opacity","keys":[{"at":t(0),"value":0},{"at":t(2),"value":1},{"at":t(3),"value":0}]}]}}}
      ]}},
    {"op":"create","id":"turn","name":"Half speed","object":{
      "kind":"shot","source":"finish","size":size,"duration":t(6),
      "time_map":[{"at":t(0),"input":t(0)},{"at":t(6),"input":t(3)}]}},
    {"op":"create","id":"band","name":"Inlay","object":{
      "kind":"clip","source":"turn","span":{"start":t(1),"duration":t(5)}}},
    {"op":"set_material","id":"space","layer":"base","material":{"texture":"band"}},
    {"op":"set_material","id":"space","layer":"lamp","material":{"texture":"band"}}
  ])))?;
  let uses = p.input_occurrences(&paint)?;
  assert_eq!(uses.len(), 2);
  for item in &uses {
    let route = &item.route;
    assert_eq!(route.layer_owners, [id("space"), id("finish")]);
    assert_eq!(route.layers[1], id("glint"));
    // The base advances the texture by one second relative to the lamp.
    let at = if route.layers[0] == id("base") {
      t(1)
    } else {
      t(2)
    };
    assert_eq!(item.opacity, Some(UseOpacity::Sample { at }));
    assert_eq!(route.input_time(at)?, Some(t(2)));
    assert_eq!(p.route_opacity(route, at)?, Some(1.));
    assert!(p.route_opacity(route, t(0))?.unwrap() < 1.);
    assert_eq!(p.route_opacity(route, t(3))?, None);
  }
  let muted = p.edit(&edits(json!([
    {"op":"set_visibility","id":"space","layer":"base","visible":false}
  ])))?;
  let rows = muted.input_occurrences(&paint)?;
  let base = rows
    .iter()
    .find(|item| item.route.layers[0] == id("base"))
    .unwrap();
  assert!(!base.route.enabled);
  assert_eq!(base.opacity, None);
  assert_eq!(muted.route_opacity(&base.route, t(1))?, Some(0.));
  assert_eq!(rows.iter().filter(|item| item.route.enabled).count(), 1);
  Ok(())
}

#[test]
fn a_highlight_belongs_to_its_instance_and_survives_unlit_inspection() {
  let p = setup();
  let base = serde_json::to_value(&p).unwrap();
  assert!(!base.to_string().contains("specular"));
  let change = |color, exponent| {
    edits(
      json!([{"op":"set_material","id":"space","layer":"lamp","material":{
        "unlit":true, "specular":{"color":color,"exponent":exponent}
      }}]),
    )
  };
  let color = [0.75, 0.5, 0.25];
  let polished = p.edit(&change(color, 96.)).unwrap();
  let data = serde_json::to_value(&polished).unwrap();
  let layers = data["objects"]["space"]["object"]["layers"]
    .as_array()
    .unwrap();
  let highlight =
    layers.iter().find(|l| l["id"] == "lamp").unwrap()["material"]["specular"].clone();
  assert_eq!(highlight, json!({"color":color,"exponent":96.}));
  assert_eq!(serde_json::from_value::<Project>(data).unwrap(), polished);
  for invalid in [
    change(color, 0.),
    change(color, 2049.),
    change([-0.5, 1., 1.], 1.),
    change([1., 2., 0.], 128.),
  ] {
    assert!(
      p.edit(&invalid)
        .unwrap_err()
        .to_string()
        .contains("specular")
    );
  }
  assert_eq!(serde_json::to_value(&p).unwrap(), base);
}

#[test]
fn geometry_and_light_changes_are_explicit_and_bad_spatial_dependencies_are_atomic() {
  let p = setup();
  let edited=p.edit(&edits(json!([
    {"op":"set_material","id":"space","layer":"lamp","material":{"texture":"logo","unlit":true}},
    {"op":"set_lighting","id":"space","lighting":{"ambient":[0,0,0],"lights":[]}},
    {"op":"set_motion","id":"take","motion":{"kind":"inline","animation":{"duration":Time::seconds(3),"channels":[
      {"property":"yaw","keys":[{"at":Time::ZERO,"value":-30},{"at":Time::seconds(2),"value":20}]},
      {"property":"z","keys":[{"at":Time::ZERO,"value":90}]}
    ]}}}
  ]))).unwrap();
  let pic = edited.picture(&id("take"), Time::seconds(1)).unwrap();
  close(pic.camera.yaw, -5.);
  assert_eq!(pic.sources().len(), 2);
  assert_eq!(p.occurrences(&id("logo")).unwrap().len(), 1);
  assert_eq!(edited.occurrences(&id("logo")).unwrap().len(), 2);
  assert_eq!(edited.source_uses(None).unwrap().count(&id("logo")), 2);
  let snapshot = serde_json::to_vec(&p).unwrap();
  for (change, reason) in [
    (
      json!({"op":"set_material","id":"space","layer":"lamp","material":{"texture":"space"}}),
      "cycle",
    ),
    (
      json!({"op":"set_material","id":"space","layer":"base","material":{"texture":"solid"}}),
      "visual",
    ),
    (
      json!({"op":"set_material","id":"space","layer":"lamp","material":{"albedo":[-1,0,0]}}),
      "albedo",
    ),
    (
      json!({"op":"set_lighting","id":"take","lighting":{"lights":[]}}),
      "3D scene",
    ),
    (
      json!({"op":"set_lighting","id":"space","lighting":{"lights":[{"id":"key","source":{"kind":"directional","toward":[0,0,0]},"color":[1,1,1]}]}}),
      "invalid light",
    ),
    (
      json!({"op":"set_lens","id":"take","lens":{"aperture":1,"focus_distance":100},"target":{"layer":"lamp","depth":-0.1}}),
      "anchor depth",
    ),
    (
      json!({"op":"create","id":"flat","name":"Invalid","object":{"kind":"scene_2d","size":{"width":100,"height":100},"duration":Time::seconds(1),"layers":[
        {"id":"solid","source":"solid","span":{"start":Time::ZERO,"duration":Time::seconds(1)},"transform":{"width":10,"height":10}}
      ]}}),
      "3D scene",
    ),
  ] {
    let e = p
      .edit(&edits(
        json!([{"op":"rename","id":"film","name":"No change"},change]),
      ))
      .unwrap_err()
      .to_string();
    assert!(e.contains(reason), "{e}");
  }
  assert_eq!(snapshot, serde_json::to_vec(&p).unwrap());
}

#[test]
fn invalid_mesh_data_is_rejected_before_rendering() {
  let v = |x: f32, y: f32| json!({"position":[x,y,0.]});
  let change = |verts: Value, face: Value| {
    edits(
      json!([{"op":"create","id":"mesh","name":"Wing","object":{"kind":"geometry","shape":"indexed","vertices":verts,"triangles":[face]}}]),
    )
  };
  let good = json!([v(0., 0.), v(1., 0.), v(0., 1.)]);
  let tri = json!([0, 1, 2]);
  let p = Project::default()
    .edit(&change(good.clone(), tri.clone()))
    .unwrap();
  let mesh = id("mesh");
  let content = p.source_at(&mesh, Time::ZERO).unwrap();
  let payload = serde_json::to_string(&content).unwrap();
  assert!(!payload.contains("vertices") && payload.contains("mesh"));
  for (vertices, indices) in [
    (good.clone(), json!([0, 1, 3])),
    (good.clone(), json!([0, 1, 0])),
    (json!([v(1., 1.), v(0., 0.), v(2., 2.)]), tri.clone()),
    (
      json!([v(0.,0.),v(1.,0.),{"position":[0,1,0],"normal":[0,0,0]}]),
      tri,
    ),
  ] {
    assert!(Project::default().edit(&change(vertices, indices)).is_err());
  }
  let mut extra = serde_json::to_value(&setup().get(&id("space")).unwrap().object).unwrap();
  extra["camera"] = json!({"yaw":25});
  assert!(serde_json::from_value::<Object>(extra).is_err());
}

#[test]
fn lamps_follow_the_scene_clock_in_a_trimmed_shot_and_a_model_portrait() -> Result<(), Error> {
  let p = setup();
  let change = |intensity: Value| {
    p.edit(&edits(
      json!([{"op":"set_lighting","id":"space","lighting":{"lights":[
        {"id":"key","intensity":intensity,"contribution":"specular","color":[1,0.75,0.5],
         "source":{"kind":"directional","toward":[1,1,1]}},
        {"id":"fill","contribution":"diffuse","color":[0.5,0.5,0.5],
         "source":{"kind":"point","position":[0,0,-300],"radius":100}}
      ]}}]),
    ))
  };
  let keys = json!([{"at":Time::ZERO,"value":0},{"at":Time::seconds(4),"value":8}]);
  let lit = change(json!({"keys":keys}))?;
  let scene = id("space");
  for n in [0, 2, 1, 0] {
    let frame = lit.frame(&id("film"), Time::seconds(n))?;
    let sub = lit.instance_picture(&scene, &id("base"), Time::seconds(n + 1))?;
    for content in [&frame.picture.content, &sub.content] {
      let Content::Scene {
        lighting: Some(lights),
        ..
      } = content
      else {
        panic!()
      };
      assert_eq!(lights.lights[0].contribution, LightContribution::Specular);
      assert_eq!(lights.lights[0].intensity, (2 * (n + 1)) as f64);
      assert_eq!(lights.lights[1].contribution, LightContribution::Diffuse);
      assert_eq!(lights.lights[1].intensity, 1.);
    }
  }
  assert_eq!(
    lit.get(&scene)?.object.lighting().unwrap().lights[0]
      .intensity
      .keys()
      .len(),
    2
  );
  for invalid in [
    json!(-0.01),
    json!(65),
    json!({"keys":[]}),
    json!({"keys":[{"at":Time::seconds(5),"value":1}]}),
    json!({"keys":[{"at":Time::ZERO,"value":64.1}]}),
  ] {
    assert!(change(invalid).is_err());
  }
  Ok(())
}

#[test]
fn instance_bounds_follow_local_pivots_and_fresh_geometry_across_edits() {
  let p=setup().edit(&edits(json!([
    {"op":"create","id":"model","name":"Offset mesh","object":{"kind":"geometry","shape":"indexed",
      "vertices":[{"position":[3,1,-1]},{"position":[3,2,1]},{"position":[5,2,0]}],"triangles":[[0,1,2]]}},
    {"op":"create","id":"prop","name":"Sign","object":{"kind":"scene_3d","size":{"width":200,"height":100},"duration":Time::seconds(1),
      "layers":[{"id":"rim","source":"model","span":{"start":Time::ZERO,"duration":Time::seconds(1)},
        "transform":{"width":4,"height":8,"depth":3,"x":-16,"y":-12,"z":15}}]}},
    {"op":"create","id":"assembly","name":"Whole set","object":{"kind":"scene_3d","size":{"width":200,"height":100},"duration":Time::seconds(1),
      "layers":[{"id":"hero","source":"prop","span":{"start":Time::ZERO,"duration":Time::seconds(1)},
        "transform":{"width":400,"height":100,"depth":3,"yaw":90,"x":5}}]}}
  ]))).unwrap();
  let bounds = |project: &Project| {
    let Content::Scene { layers, .. } = project.source_at(&id("assembly"), Time::ZERO).unwrap()
    else {
      panic!("missing assembly")
    };
    layers[0].inspection_box()
  };
  let t = bounds(&p);
  close(t.x, 50.);
  close(t.y, 0.);
  close(t.z, 0.);
  close(t.width, 16.);
  close(t.height, 8.);
  close(t.depth, 18.);
  let changed = p
    .edit(&edits(
      json!([{"op":"replace","id":"model","object":{"kind":"geometry","shape":"box"}}]),
    ))
    .unwrap();
  let second = bounds(&changed);
  close(second.width, 8.);
  close(second.z, 32.);
  assert_eq!(bounds(&p), t);
  let index = SourceIndex::new(&p);
  let query = SearchTerms::new("scene 3D rim");
  let hits = index.find(&query).collect::<Vec<_>>();
  assert!(
    hits
      .iter()
      .any(|entry| entry.id == &id("prop") && entry.kind == SourceKind::Scene3D)
  );
  assert!(
    hits
      .iter()
      .any(|entry| entry.id == &id("space") && entry.kind == SourceKind::Scene3D)
  );
}

fn sail() -> Project {
  let d = Time::seconds(3);
  let span = json!({"start":Time::ZERO,"duration":d});
  let size = json!({"width":400,"height":240});
  Project::default().edit(&edits(json!([
    {"op":"create","id":"cloth","name":"Cloth","object":{"kind":"geometry","shape":"indexed",
      "vertices":[{"position":[0,0,0],"normal":[0,0,1]},{"position":[1,0,0],"normal":[1,0,1]},
        {"position":[0,1,0],"uv":[0,1]}],"triangles":[[0,1,2]]}},
    {"op":"create","id":"boat","name":"Boat","object":{"kind":"scene_3d","size":size,"duration":d,
      "layers":[{"id":"sail","source":"cloth","span":span,"transform":{"width":100,"height":150,"depth":50}}],
      "rig":{"morphs":[{"id":"wind","control":{"min":-1,"max":1},
        "keys":[{"at":Time::ZERO,"value":0},{"at":Time::seconds(1),"value":1},{"at":Time::seconds(2),"value":-1}],
        "vertex_targets":{"sail":{"offsets":[[0,0,0],[0,0,0],[0,0,1]]}}},
        {"id":"reach","keys":[{"at":Time::ZERO,"value":0},{"at":Time::seconds(1),"value":1}],
          "vertex_targets":{"sail":{"offsets":[[0,0,0],[1,0,0],[0,0,0]]}},"opacity_targets":{"sail":-0.25}}
      ]}}},
    {"op":"create","id":"fleet","name":"Two boats","object":{"kind":"scene_3d","size":size,"duration":d,"layers":[
      {"id":"left","source":"boat","span":span,"transform":{"width":200,"height":120}},
      {"id":"right","source":"boat","span":span,"transform":{"width":200,"height":120}}]}},
    {"op":"set_layer_control","id":"fleet","layer":"right","scene":"boat","control":"wind","value":-0.5}
  ]))).unwrap()
}

#[test]
fn indexed_morphs_follow_each_placement_preserving_topology_shading_and_bounds() -> Result<(), Error>
{
  use std::sync::Arc;
  let p = sail();
  let bytes = serde_json::to_vec(&p).unwrap();
  let p: Project = serde_json::from_slice(&bytes).unwrap();
  let boat = id("boat");
  let layer = id("sail");
  assert!(p.rig_drives(&boat, &layer));
  let Object::Geometry(model) = &p.get(&id("cloth"))?.object else {
    panic!()
  };
  let Geometry::Indexed {
    triangles: rest, ..
  } = &**model
  else {
    panic!()
  };
  for second in [1, 2, 0, 1] {
    let at = Time::seconds(second);
    let pose = p.scene_pose(&boat, at)?;
    assert!(!serde_json::to_string(&pose).unwrap().contains("offsets"));
    let Content::Scene { layers, .. } = p.source_at(&id("fleet"), at)? else {
      panic!()
    };
    let isolated = p.instance_picture(&boat, &layer, at)?;
    let Content::Scene { layers: solo, .. } = &isolated.content else {
      panic!()
    };
    for (i, parent) in layers.iter().enumerate() {
      let Content::Scene {
        layers: children, ..
      } = &parent.content
      else {
        panic!()
      };
      let placed = &children[0];
      if i == 0 {
        assert_eq!(placed, &solo[0]);
      }
      let Content::Geometry {
        geometry, bounds, ..
      } = &placed.content
      else {
        panic!()
      };
      let Geometry::Indexed {
        vertices,
        triangles,
      } = &**geometry
      else {
        panic!()
      };
      assert!(Arc::ptr_eq(triangles, rest));
      assert_eq!(Arc::ptr_eq(geometry, model), i == 0 && second == 0);
      let z = if i == 0 { pose.morphs[0].weight } else { -0.5 };
      assert_eq!(vertices[2].position, [0., 1., z as f32]);
      assert_eq!(vertices[2].uv, [0., 1.]);
      assert_eq!(vertices[2].normal, None);
      let [_, y, nz] = vertices[0].normal.unwrap();
      assert!((f64::from(y) + z * f64::from(nz)).abs() < 1e-6 && nz > 0.);
      assert_eq!(vertices[1].normal.unwrap()[0], 1.);
      assert_eq!(bounds.high[0], 1. + pose.morphs[1].weight);
      assert_eq!(bounds.low[2], z.min(0.));
      assert_eq!(bounds.high[2], z.max(0.));
      assert_eq!(placed.opacity, 1. - pose.morphs[1].weight * 0.25);
    }
  }
  assert_eq!(bytes, serde_json::to_vec(&p).unwrap());
  Ok(())
}

#[test]
fn indexed_morphs_validate_the_whole_control_range_and_survive_a_collapsed_face() {
  let p = sail();
  let mut rig = serde_json::to_value(&p.get(&id("boat")).unwrap().object).unwrap()["rig"].clone();
  let parsed: Rig = serde_json::from_value(rig.clone()).unwrap();
  assert_eq!(parsed.morphs[1].part_count(), 1);
  let amend = |r: &Value| p.edit(&edits(json!([{"op":"set_rig","id":"boat","rig":r}])));
  for offsets in [
    json!([[0, 0, 0]]),
    json!([[0, 0, 0], [9999, 0, 0], [0, 0, 0]]),
  ] {
    let mut bad = rig.clone();
    bad["morphs"][0]["keys"] = json!([{"at":Time::ZERO,"value":0}]);
    bad["morphs"][0]["vertex_targets"]["sail"]["offsets"] = offsets;
    assert!(amend(&bad).is_err());
  }
  assert!(
    p.edit(&edits(
      json!([{"op":"replace","id":"cloth","object":{"kind":"geometry","shape":"box"}}])
    ))
    .is_err()
  );
  rig["morphs"][0]["vertex_targets"]["sail"]["offsets"][2] = json!([0, -1, 0]);
  let collapsed = amend(&rig).unwrap();
  let Content::Scene { layers, .. } = collapsed.source_at(&id("boat"), Time::seconds(1)).unwrap()
  else {
    panic!()
  };
  let Content::Geometry { geometry, .. } = &layers[0].content else {
    panic!()
  };
  let Geometry::Indexed { vertices, .. } = &**geometry else {
    panic!()
  };
  assert_eq!(vertices[0].position, vertices[2].position);
  assert_eq!(vertices[0].normal, Some([0., 0., 1.]));
}

#[test]
fn single_instance_follows_the_rig_and_correct_texture_clock_in_isolation() {
  let p = setup();
  let set = id("space");
  for second in [0, 1, 2, 3] {
    let at = Time::seconds(second);
    let pose = p.scene_pose(&set, at).unwrap();
    for layer in [id("lamp"), id("base")] {
      let pic = p.instance_picture(&set, &layer, at).unwrap();
      let Content::Scene {
        size,
        lighting,
        layers,
        ..
      } = &pic.content
      else {
        panic!()
      };
      assert_eq!(
        *lighting,
        p.get(&set).unwrap().object.lighting().map(|v| v.sample(at))
      );
      assert_eq!(layers.len(), 1);
      let plane = &layers[0];
      assert_eq!(plane.layer, layer);
      assert_eq!(plane.transform, pose.get(&layer).unwrap().world);
      let pivot = plane.inspection_box().position();
      let [x, y] = pic.camera.project(pivot, *size, pic.size).unwrap();
      close(x, 0.5);
      close(y, 0.5);
      for corner in plane.model_bounds().corners() {
        let pt = plane.transform.point3(corner.map(|v| v + 0.5));
        let uv = pic.camera.project(pt, *size, pic.size).unwrap();
        assert!(uv.iter().all(|v| (0.04..=0.96).contains(v)));
      }
      let Content::Geometry {
        asset,
        material,
        texture,
        ..
      } = &plane.content
      else {
        panic!()
      };
      assert_eq!(asset, &id("solid"));
      assert_eq!(texture.is_some(), layer == id("base"));
      if let Some(texture) = texture.as_deref() {
        assert_eq!(material.albedo, [0.6, 0.8, 1.]);
        let Content::Media { input, .. } = texture else {
          panic!()
        };
        assert_eq!(input.media, id("video"));
        assert_eq!(input.at, Time::seconds(3 + second));
      }
    }
  }
  assert!(
    p.instance_picture(&set, &id("lamp"), Time::seconds(4))
      .is_err()
  );
  assert!(
    p.instance_picture(&set, &id("missing"), Time::ZERO)
      .is_err()
  );
  assert!(
    p.instance_picture(&id("take"), &id("base"), Time::ZERO)
      .is_err()
  );
}

#[test]
fn a_connected_assembly_includes_a_rotated_model_and_its_attachment() -> Result<(), Error> {
  let p = setup();
  let space = id("space");
  for t in [0, 1, 2, 3] {
    let at = Time::seconds(t);
    let picture = p.branch_picture(&space, &id("base"), at)?;
    let Content::Scene {
      layers,
      lighting,
      size,
      ..
    } = &picture.content
    else {
      panic!()
    };
    assert_eq!(
      *lighting,
      p.get(&space)?.object.lighting().map(|v| v.sample(at))
    );
    assert_eq!(layers.len(), 2);
    for layer in layers {
      let isolated = p.instance_picture(&space, &layer.layer, at)?;
      let Content::Scene { layers: one, .. } = &isolated.content else {
        panic!()
      };
      assert_eq!(layer, &one[0]);
      for corner in layer.model_bounds().corners() {
        let pos = layer.transform.point3(corner.map(|x| x + 0.5));
        let uv = picture.camera.project(pos, *size, picture.size).unwrap();
        assert!(uv.iter().all(|v| (0.039..=0.961).contains(v)));
      }
    }
  }
  Ok(())
}
