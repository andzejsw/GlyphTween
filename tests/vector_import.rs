use resvg::{tiny_skia, usvg};
use serde_json::{Value, json};
use std::{fs, process::Command};

const ART: &str = r##"<?xml version="1.0" encoding="utf-8"?>
<vector xmlns:a="http://schemas.android.com/apk/res/android"
    a:name="dial" a:width="48dp" a:height="24dp"
    a:viewportWidth="24" a:viewportHeight="12" a:alpha=".8">
    <!-- Preserve the explicit name even though the anonymous path comes first. -->
    <group a:pivotX="7" a:pivotY="6" a:rotation="30" a:translateX="2"
           a:translateY="-1" a:scaleX=".9" a:scaleY=".9">
        <path a:pathData="m1 5 a4 4 0 0 1 8 0Z" a:fillType="evenOdd"
              a:fillColor="#80Aa3311" a:fillAlpha=".5"
              a:strokeColor="#8F0C" a:strokeAlpha=".75" a:strokeWidth="1.5"
              a:strokeLineCap="square" a:strokeLineJoin="miter" a:strokeMiterLimit="7"/>
    </group>
    <path a:name="path1" a:pathData="M3 3L6 3L6 6Z" a:fillColor="#ABC"/>
</vector>"##;

fn vector(children: &str) -> String {
    format!(
        r#"<vector xmlns:a="http://schemas.android.com/apk/res/android"
          a:viewportWidth="24" a:viewportHeight="24">{children}</vector>"#
    )
}

fn import(xml: &str) -> Result<Value, glyphtween::Error> {
    glyphtween::execute(json!({"command":"import","source":xml}))
}

fn frame(project: &Value, at: f64) -> tiny_skia::Pixmap {
    let response =
        glyphtween::execute(json!({"command":"frame","project":project,"at":at})).unwrap();
    let tree =
        usvg::Tree::from_str(response["svg"].as_str().unwrap(), &usvg::Options::default()).unwrap();
    let mut image = tiny_skia::Pixmap::new(24, 24).unwrap();
    resvg::render(&tree, tiny_skia::Transform::identity(), &mut image.as_mut());
    image
}

#[test]
fn cli_and_api_keep_viewport_names_paint_and_group_transforms() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("dial.xml"), ART).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_glyphtween"))
        .current_dir(dir.path())
        .args(["import", "dial.xml", "-o", "dial.json", "--json"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    let bytes = fs::read(dir.path().join("dial.json")).unwrap();
    let project: Value = serde_json::from_slice(&bytes).unwrap();
    let api = import(ART).unwrap();
    assert_eq!(api["project"], project);
    assert_eq!(api["warnings"], json!([]));
    assert_eq!(report["warnings"], api["warnings"]);
    assert_eq!(report["tracks"], 4);
    assert_eq!(project["version"], 2);
    assert_eq!(project["duration_ms"], 1000);
    let tracks = project["tracks"].as_array().unwrap();
    for t in tracks {
        let keys = t["keyframes"].as_array().unwrap();
        assert_eq!(keys.len(), 2);
        assert_eq!(keys[0]["svg"], keys[1]["svg"]);
        assert_eq!(keys[0]["pose"], keys[1]["pose"]);
    }
    assert_eq!(tracks[0]["id"], "dial");
    assert_eq!(tracks[0]["keyframes"][0]["pose"]["opacity"], 0.8);
    assert_eq!(tracks[1]["parent"], "dial");
    let group = &tracks[1]["keyframes"][0]["pose"];
    assert_eq!(group["translate"], json!([2., -1.]));
    assert_eq!(group["pivot"], json!([7., 6.]));
    assert_eq!(group["rotation"], 30.);
    assert_eq!(group["scale"], json!([0.9, 0.9]));
    assert_eq!(tracks[2]["parent"], tracks[1]["id"]);
    assert_ne!(tracks[2]["id"], "path1");
    assert_eq!(tracks[3]["id"], "path1");
    let key = &tracks[2]["keyframes"][0];
    let pose = &key["pose"];
    assert_eq!(pose["fill"], "#aa3311");
    assert_eq!(pose["fill_opacity"], 64. / 255.);
    assert_eq!(pose["stroke"], "#ff00cc");
    assert_eq!(pose["stroke_opacity"], 0.4);
    assert_eq!(pose["stroke_width"], 1.5);
    let svg = key["svg"].as_str().unwrap();
    for attr in [
        r#"viewBox="0 0 24 12""#,
        r#"fill-rule="evenodd""#,
        r#"stroke-linecap="square""#,
        r#"stroke-miterlimit="7""#,
    ] {
        assert!(svg.contains(attr), "{svg}");
    }
    assert!(svg.contains('C'), "{svg}");
    let exported =
        glyphtween::execute(json!({"command":"export","format":"vector","project":project}))
            .unwrap();
    let reread = import(exported["xml"].as_str().unwrap()).unwrap();
    assert_eq!(
        frame(&project, 0.).data(),
        frame(&reread["project"], 1.).data()
    );
}

#[test]
fn nested_clips_apply_only_to_later_siblings_in_the_transformed_group() {
    let xml = vector(
        r##"
        <group a:translateX="2">
          <path a:fillColor="#00f" a:pathData="M0 0H20V20H0Z"/>
          <clip-path a:name="left" a:pathData="M0 0H10V20H0Z"/>
          <path a:fillColor="#0f0" a:pathData="M0 0H20V20H0Z"/>
          <clip-path a:name="top" a:pathData="M0 0H20V10H0Z"/>
          <path a:fillColor="#f00" a:pathData="M0 0H20V20H0Z"/>
        </group>
        <path a:fillColor="#80FFFFFF" a:pathData="M15 20H24V24H15Z"/>"##,
    );
    let imported = import(&xml).unwrap();
    let project = &imported["project"];
    assert_eq!(project["tracks"][3]["mask"], true);
    assert_eq!(project["tracks"][5]["parent"], "left");
    for at in [0., 0.5, 1.] {
        let image = frame(project, at);
        assert_eq!(image.pixel(1, 4).unwrap().alpha(), 0);
        assert_eq!(image.pixel(11, 4).unwrap().red(), 255);
        assert_eq!(image.pixel(11, 13).unwrap().green(), 255);
        assert_eq!(image.pixel(12, 4).unwrap().blue(), 255);
        assert_eq!(image.pixel(17, 22).unwrap().alpha(), 128);
    }
}

#[test]
fn trim_uses_a_single_stroke_and_warns_about_nonuniform_scaling() {
    let path = r##"<path a:strokeColor="#fff" a:strokeWidth="2" a:fillColor="#00000000"
              a:trimPathStart=".1" a:trimPathEnd=".6" a:trimPathOffset=".1"
              a:pathData="M0 12H20"/>"##;
    let result = import(&vector(path)).unwrap();
    let image = frame(&result["project"], 0.25);
    for (x, alpha) in [(2, 0), (5, 255), (12, 255), (15, 0)] {
        assert_eq!(image.pixel(x, 12).unwrap().alpha(), alpha);
    }
    let result = import(&vector(&format!(r#"<group a:scaleY="2">{path}</group>"#))).unwrap();
    assert!(result["warnings"][0].as_str().unwrap().contains("stroke"));
    let filled = path.replace("#00000000", "#f00");
    assert_eq!(
        import(&vector(&filled)).unwrap_err().code,
        "UNSUPPORTED_VECTOR"
    );
    let wrapped = path.replace(r#"trimPathStart=".1""#, r#"trimPathStart=".9""#);
    let result = import(&vector(&wrapped)).unwrap();
    let image = frame(&result["project"], 0.5);
    for (x, alpha) in [(1, 255), (12, 255), (15, 0), (19, 0)] {
        assert_eq!(image.pixel(x, 12).unwrap().alpha(), alpha);
    }
    let overflow = wrapped.replace(r#"trimPathStart=".9""#, r#"trimPathStart="1.1""#);
    assert_eq!(
        import(&vector(&overflow)).unwrap_err().code,
        "INVALID_VECTOR"
    );
}

#[test]
fn rejects_malformed_unsafe_or_unresolved_xml_without_writing_output() {
    let path = r##"<path a:name="p" a:pathData="M0 0H10" a:fillColor="#000"/>"##;
    for xml in [
        "<vector>".into(),
        vector(""),
        vector(&path.repeat(2)),
        vector(path).replace("viewportWidth=\"24\"", "viewportWidth=\"0\""),
        vector(path).replace("#000", "#12345"),
        vector(path).replace("M0 0H10", "M0 0&quot;/&gt;"),
        format!(
            "<!DOCTYPE vector [<!ENTITY file SYSTEM \"file:///never\">]>{}",
            vector("&file;")
        ),
    ] {
        let err = import(&xml).unwrap_err();
        assert_eq!(err.exit, 2, "{xml} {err:?}");
        assert!(!err.hint.is_empty());
    }
    for xml in [
        "<animated-vector/>".into(),
        vector("<?xml-stylesheet href='file.svg'?>"),
        vector("<gradient/>"),
        vector(path).replace("#000", "@color/primary"),
        vector(path).replace("#000", "?attr/tint"),
        vector(path).replace("a:fillColor", "a:unknown"),
        vector(path).replace("a:fillColor", "fillColor"),
        vector(path).replace("apk/res/android", "apk/res/wrong"),
        vector(&format!(
            "{}{path}{}",
            "<group>".repeat(33),
            "</group>".repeat(33)
        )),
        vector(&r#"<path a:pathData="M1 1L2 2"/>"#.repeat(128)),
    ] {
        let err = import(&xml).unwrap_err();
        assert_eq!(err.code, "UNSUPPORTED_VECTOR", "{xml} {err:?}");
        assert!(!err.hint.is_empty());
    }
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("unsupported.xml"),
        vector(path).replace("#000", "@color/accent"),
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_glyphtween"))
        .current_dir(dir.path())
        .args(["import", "unsupported.xml", "-o", "bad.json", "--json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(3));
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["code"], "UNSUPPORTED_VECTOR");
    assert!(report["hint"].as_str().unwrap().contains("fillColor"));
    assert!(!dir.path().join("bad.json").exists());
}
