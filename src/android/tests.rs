use super::*;
use crate::svg::{Pair, timeline::Spec};

const PLAY: &str = include_str!("../../examples/play.svg");
const PAUSE: &str = include_str!("../../examples/pause.svg");

#[test]
fn each_demo_binds_all_paths_and_uses_linear_time() {
    for (a, b, count) in [
        (PLAY, PAUSE, 1),
        (
            include_str!("../../examples/menu.svg"),
            include_str!("../../examples/close.svg"),
            3,
        ),
        (
            include_str!("../../examples/plus.svg"),
            include_str!("../../examples/minus.svg"),
            1,
        ),
    ] {
        let pair = Pair::parse(a, b).unwrap();
        let xml = export(&pair.animate(300), true).unwrap();
        let doc = Document::parse(&xml).unwrap();
        let targets = doc.descendants().filter(|n| n.has_tag_name("target"));
        assert_eq!(targets.clone().count(), count);
        for target in targets {
            let id = target.attribute((ANDROID, "name"));
            let path = doc
                .descendants()
                .find(|n| n.has_tag_name("path") && n.attribute((ANDROID, "name")) == id)
                .unwrap();
            let anim = target
                .descendants()
                .find(|n| n.has_tag_name("objectAnimator"))
                .unwrap();
            assert_eq!(
                anim.attribute((ANDROID, "interpolator")),
                Some("@android:interpolator/linear")
            );
            assert_eq!(
                path.attribute((ANDROID, "pathData")),
                anim.attribute((ANDROID, "valueFrom"))
            );
            if a != PLAY {
                assert_eq!(path.attribute((ANDROID, "strokeLineCap")), Some("round"));
                assert_eq!(path.attribute((ANDROID, "strokeWidth")), Some("2.5"));
            }
        }
    }
}

#[test]
fn static_vectors_handle_origins_default_fill_and_android_alpha_order() {
    let svg = r##"<svg viewBox="-4 3 32 16"><path d="M1 1 L2 2"/><path d="M3 3 L4 4" fill="none" stroke="#11223344" stroke-opacity="0.5"/></svg>"##;
    let xml = export(svg, false).unwrap();
    assert!(xml.contains(r#"android:translateX="4" android:translateY="-3""#));
    assert!(xml.contains(r##"android:fillColor="#000000""##));
    assert!(xml.contains(r##"android:strokeColor="#44112233" android:strokeWidth="1""##));
    assert!(xml.contains(r#"android:strokeAlpha="0.5""#));
    assert!(!xml.contains("objectAnimator"));
}

#[test]
fn multiple_intervals_preserve_delay_and_individual_easings() {
    let mut spec = Spec::sequence(
        vec![PLAY.into(), PAUSE.into(), PLAY.into()],
        600,
        50,
        false,
        false,
        None,
    );
    spec.tracks[0].keyframes[1].at = 0.25;
    spec.tracks[0].keyframes[1].easing = Some("ease-in-out".into());
    let xml = export(&spec.compile().unwrap().animate(), true).unwrap();
    let doc = Document::parse(&xml).unwrap();
    let anims: Vec<_> = doc
        .descendants()
        .filter(|n| n.has_tag_name("objectAnimator"))
        .collect();
    assert_eq!(anims.len(), 2);
    assert_eq!(anims[0].attribute((ANDROID, "duration")), Some("150"));
    assert_eq!(anims[1].attribute((ANDROID, "duration")), Some("450"));
    assert_eq!(anims[0].attribute((ANDROID, "startOffset")), Some("50"));
    assert!(!anims[1].has_attribute((ANDROID, "startOffset")));
    assert!(
        anims[1]
            .descendants()
            .any(|n| n.has_tag_name("pathInterpolator"))
    );
    spec.repeat = true;
    assert_eq!(
        export(&spec.compile().unwrap().animate(), true)
            .unwrap_err()
            .exit,
        3
    );
}

#[test]
fn transforms_are_supported_but_compositing_is_not_silently_removed() {
    let mut spec = Spec::sequence(vec![PLAY.into(), PAUSE.into()], 300, 0, true, false, None);
    spec.tracks[0].keyframes[1].pose.rotation = 90.;
    let xml = export(&spec.compile().unwrap().animate(), true).unwrap();
    assert!(xml.contains(r#"android:propertyName="rotation""#));
    assert!(xml.contains(r#"android:repeatCount="infinite""#));
    spec.tracks[0].keyframes[1].pose.opacity = 0.5;
    assert_eq!(
        export(&spec.compile().unwrap().animate(), true)
            .unwrap_err()
            .code,
        "UNSUPPORTED_ANDROID"
    );
}
