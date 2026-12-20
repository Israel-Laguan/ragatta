use super::*;

fn cam() -> CameraDef {
    CameraDef {
        id: String::new(),
        name: String::new(),
        pos: [0.0, 1.0, 5.0],
        target: [0.0, 1.0, 0.0],
        roll_deg: 0.0,
        focal_length_mm: 50.0,
        sensor_height_mm: 24.0,
    }
}

/// A standing figure facing the camera; `head_y` moves only the head and eyes.
fn figure(head_y: f32) -> PlacementObservation {
    let lm = [
        ("head", [0.0, head_y, 0.0]),
        ("neck", [0.0, 1.6, 0.0]),
        ("hand.L", [0.4, 1.0, 0.0]),
        ("hand.R", [-0.4, 1.0, 0.0]),
        ("eye.L", [0.03, head_y + 0.08, 0.1]),
        ("eye.R", [-0.03, head_y + 0.08, 0.1]),
        ("upper_arm.L", [0.2, 1.5, 0.0]),
        ("upper_arm.R", [-0.2, 1.5, 0.0]),
        ("thigh.L", [0.1, 0.9, 0.0]),
        ("thigh.R", [-0.1, 0.9, 0.0]),
    ];
    PlacementObservation {
        id: "hero".into(),
        world_position: None,
        visible_px: 100,
        silhouette_px: 100,
        bounds: Some([60, 10, 100, 80]),
        landmarks: Some(lm.into_iter().map(|(k, v)| (k.to_string(), Some(v))).collect()),
        contacts: None,
    }
}

fn one(o: PlacementObservation) -> Value {
    report(&cam(), 160, 90, &[o]).remove(0)
}

fn near(v: &Value, want: f64) {
    assert!((v.as_f64().unwrap() - want).abs() < 2e-3, "{v} != {want}");
}

#[test]
fn projection_matches_the_look_at_camera() {
    let c = cam();
    assert_eq!(project(&c, 160, 90, [0.0, 1.0, 0.0]), Some([0.5, 0.5]));
    assert!(project(&c, 160, 90, [0.0, 1.0, 9.0]).is_none(), "behind the camera");
    // +x is screen-right; +y is screen-up (smaller v). Half-height at 5 m with a 24/50 sensor is 1.2 m.
    let [u, v] = project(&c, 160, 90, [1.0, 2.2, 0.0]).unwrap();
    assert!(u > 0.5 && (v - 0.0).abs() < 1e-4);
    // Rolling the camera 90 degrees swaps the axes.
    let rolled = CameraDef { roll_deg: 90.0, ..c };
    let [u, v] = project(&rolled, 160, 90, [0.0, 2.0, 0.0]).unwrap();
    assert!((v - 0.5).abs() < 1e-4 && u != 0.5);
    // Straight down, Bevy's look_to fallback puts world -Z on screen-right and -X on screen-up.
    let down = CameraDef { pos: [0.0, 5.0, 0.0], target: [0.0, 0.0, 0.0], ..cam() };
    let [u, v] = project(&down, 160, 90, [0.0, 0.0, -1.0]).unwrap();
    assert!(u > 0.6 && (v - 0.5).abs() < 1e-4, "{u} {v}");
    let [u, v] = project(&down, 160, 90, [-1.0, 0.0, 0.0]).unwrap();
    assert!((u - 0.5).abs() < 1e-4 && v < 0.4, "{u} {v}");
}

#[test]
fn centered_figure_reports_framing_metrics() {
    let r = one(figure(1.8));
    assert_eq!(r["visible"], true);
    near(&r["screen"][0], 0.5);
    near(&r["height"], 70.0 / 90.0);
    near(&r["visibleFraction"], 1.0);
    // Head bone at 1.8 m, head top 0.2 m above it.
    near(&r["headTopMargin"], 0.0833);
    assert_eq!(r["headClipped"], false);
    assert_eq!(r["headTopSource"], "bone");
    near(&r["torsoHeightFraction"], 0.25);
    assert_eq!(r["landmarks"]["hand.L"]["world"], json!([0.4, 1.0, 0.0]));
    near(&r["landmarks"]["head"]["screen"][0], 0.5);
    assert_eq!(r["landmarks"]["eye.R"]["world"], json!([-0.03, 1.88, 0.1]));
    assert!(r["landmarks"]["eye.L"]["screen"][0].as_f64().unwrap() > 0.5);
    assert_eq!(r["unavailable"], json!({}));
}

#[test]
fn a_head_near_the_top_edge_is_clipped() {
    // The bone is 0.104 below the top edge, but the head top is within 0.04.
    assert!(project(&cam(), 160, 90, [0.0, 1.95, 0.0]).unwrap()[1] > 0.1);
    let r = one(figure(1.95));
    near(&r["headTopMargin"], 0.0208);
    assert_eq!(r["headClipped"], true);
    // A head mesh above the bone estimate wins; one below it (eyes) does not.
    let with_mesh = |y| {
        let mut o = figure(1.8);
        o.landmarks.as_mut().unwrap().insert(HEAD_TOP.into(), Some([0.0, y, 0.0]));
        one(o)
    };
    let r = with_mesh(2.15);
    assert_eq!((&r["headTopSource"], &r["headClipped"]), (&json!("mesh"), &json!(true)));
    near(&r["headTopMargin"], 0.0208);
    assert_eq!(with_mesh(1.9)["headTopSource"], "bone");
    // Above the frame the margin goes negative and is still clipped.
    let r = one(figure(2.6));
    assert!(r["headTopMargin"].as_f64().unwrap() < 0.0);
    assert_eq!(r["headClipped"], true);
}

#[test]
fn missing_data_is_null_with_a_reason() {
    let mut no_head = figure(1.8);
    no_head.landmarks.as_mut().unwrap().insert("head".into(), None);
    let r = one(no_head);
    assert!(r["headClipped"].is_null() && r["headTopMargin"].is_null() && r["landmarks"]["head"].is_null());
    assert_eq!(r["unavailable"]["headClipped"], "missingBone");
    assert_eq!(r["unavailable"]["headTopSource"], "missingBone");
    assert_eq!(r["unavailable"]["landmarks.head"], "missingBone");
    near(&r["torsoHeightFraction"], 0.25);

    let mut no_hip = figure(1.8);
    no_hip.landmarks.as_mut().unwrap().remove("thigh.R");
    let r = one(no_hip);
    assert!(r["torsoHeightFraction"].is_null());
    assert_eq!(r["unavailable"]["torsoHeightFraction"], "missingBone");
    assert_eq!(r["headClipped"], false);

    // Torso fallback: chest and pelvis stand in for the shoulder and hip pairs.
    let mut spine_only = figure(1.8);
    let lm = spine_only.landmarks.as_mut().unwrap();
    lm.retain(|k, _| !k.starts_with("upper_arm") && !k.starts_with("thigh"));
    lm.extend([("chest".to_string(), Some([0.0, 1.5, 0.0])), ("pelvis".to_string(), Some([0.0, 0.9, 0.0]))]);
    near(&one(spine_only)["torsoHeightFraction"], 0.25);

    let r = one(PlacementObservation { landmarks: None, ..figure(1.8) });
    assert!(r["headClipped"].is_null() && r["torsoHeightFraction"].is_null());
    assert_eq!(r["unavailable"]["torsoHeightFraction"], "noSkeleton");
    assert_eq!(r["visible"], true, "no skeleton does not hide the placement");

    let r = one(PlacementObservation { silhouette_px: 0, visible_px: 0, bounds: None, ..figure(1.8) });
    assert!(r["visibleFraction"].is_null() && r["bounds"].is_null() && r["screen"].is_null() && r["height"].is_null());
    assert_eq!(r["unavailable"]["visibleFraction"], "noInFrameSilhouette");
    assert_eq!(r["visible"], false);
}

#[test]
fn visible_fraction_covers_hidden_overlapping_and_clear() {
    let fraction = |visible_px| one(PlacementObservation { visible_px, ..figure(1.8) })["visibleFraction"].clone();
    assert_eq!(fraction(0), json!(0.0));
    near(&fraction(40), 0.4);
    assert_eq!(fraction(100), json!(1.0));
    assert_eq!(one(PlacementObservation { visible_px: 0, ..figure(1.8) })["visible"], false);
}

#[test]
fn overlay_boxes_and_ids_come_from_the_report() {
    let records = report(
        &cam(),
        160,
        90,
        &[
            figure(1.8),
            PlacementObservation { id: "none".into(), world_position: None, bounds: None, silhouette_px: 0, visible_px: 0, landmarks: None, contacts: None },
        ],
    );
    let mut img = image::RgbaImage::from_pixel(160, 90, image::Rgba([0, 0, 0, 255]));
    draw_overlay(&mut img, &records);
    let px = |x, y| img.get_pixel(x, y).0;
    let b = &records[0]["bounds"];
    let (x0, y0) = ((b["left"].as_f64().unwrap() * 160.0).round() as u32, (b["top"].as_f64().unwrap() * 90.0).round() as u32);
    let (x1, y1) = ((b["right"].as_f64().unwrap() * 160.0).round() as u32, (b["bottom"].as_f64().unwrap() * 90.0).round() as u32);
    assert_eq!((x0, y0, x1, y1), (60, 10, 100, 80));
    for (x, y) in [(x0, y0 + 20), (x1, y0 + 20), (x0 + 20, y1), (x1, y1)] {
        assert_eq!(px(x, y), [0, 230, 90, 255], "box edge at {x},{y}");
    }
    assert_eq!(px(x0 + 20, y0 + 40), [0, 0, 0, 255], "box interior is untouched");
    // "hero": the H glyph's first row is #.#, drawn at (x0+2, y0+2) with scale 1.
    assert_eq!(px(x0 + 2, y0 + 2), [0, 230, 90, 255]);
    assert_eq!(px(x0 + 3, y0 + 2), [0, 0, 0, 255]);
    assert_eq!(px(x0 + 4, y0 + 2), [0, 230, 90, 255]);
    // Crosshair at the centre; thirds line is a blend, not a solid colour.
    assert_eq!(px(80, 45), [255, 40, 40, 255]);
    assert!(px(53, 5)[0] > 0 && px(53, 5)[0] < 255);
}

#[test]
fn a_long_id_near_the_right_edge_stays_inside_the_image() {
    let o = PlacementObservation { id: "LLLLLLLLLLLLLLLLLL".into(), bounds: Some([150, 86, 159, 89]), ..figure(1.8) };
    let mut img = image::RgbaImage::from_pixel(160, 90, image::Rgba([0, 0, 0, 255]));
    draw_overlay(&mut img, &report(&cam(), 160, 90, &[o]));
    // 18 glyphs are 71 px wide: the label starts at x 89 and its last row sits on the bottom edge (y 89). L's last row is ###.
    assert_eq!(img.get_pixel(89, 85).0, [0, 230, 90, 255], "first glyph's top-left");
    assert_eq!(img.get_pixel(88, 85).0, [0, 0, 0, 255], "nothing left of the shifted label");
    // The 18th glyph starts at x 157, so the whole ID is drawn.
    assert_eq!((img.get_pixel(157, 85).0, img.get_pixel(158, 85).0), ([0, 230, 90, 255], [0, 0, 0, 255]), "last glyph's top row");
}

#[test]
fn body_landmarks_are_opt_in_and_keep_missing_joint_reasons() {
    let actor = figure(1.8);
    assert!(one(actor.clone())["landmarks"].get("upper_arm.L").is_none());
    let report = report_with_body(&cam(), 160, 90, &[actor], true);
    let p = &report[0];
    assert_eq!(p["landmarks"]["upper_arm.L"]["world"], json!([0.2, 1.5, 0.0]));
    near(&p["landmarks"]["upper_arm.L"]["screen"][1], 0.29167);
    assert_eq!(p["unavailable"]["landmarks.foot.R"], "missingBone");
}
