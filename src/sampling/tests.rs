use super::*;
use crate::svg::{Pair, timeline::Spec};

fn icon(body: &str) -> String {
    format!("<svg viewBox='0 0 24 24'>{body}</svg>")
}

#[test]
fn direct_animation_matches_the_pair_sampler() {
    let pair = Pair::parse(
        &icon("<path d='M1 1 H10 V5 Z'/>"),
        &icon("<path d='M3 3 H15 V10 Z'/>"),
    )
    .unwrap();
    for t in [0., 0.25, 0.5, 1.] {
        let frame = sample(&pair.animate(300), t).unwrap();
        assert_eq!(frame, sample(&pair.frame(t), 0.).unwrap());
        assert!(!frame.contains("animate"));
    }
}

#[test]
fn timeline_exports_and_direct_frames_render_the_same() {
    for project in [
        include_str!("../../docs/checkmark.json"),
        include_str!("../../docs/layers.json"),
        include_str!("../../docs/spinner.json"),
    ] {
        let timeline = serde_json::from_str::<Spec>(project)
            .unwrap()
            .compile()
            .unwrap();
        let svg = timeline.animate();
        for t in [0., 0.17, 0.5, 0.73, 1.] {
            let frame = sample(&svg, t).unwrap();
            assert!(!frame.contains("animate"));
            let render = |s: &str| crate::quality::raster(s, 96).unwrap().1.take();
            let expected = render(&timeline.frame(t));
            let actual = render(&frame);
            assert!(expected == actual, "timeline differed at {t}");
        }
    }
}

#[test]
fn uses_normalized_time_after_shared_delay_and_ignores_loop_reset() {
    let svg = icon(
        "<g transform='translate(0 0)'>
        <animateTransform attributeName='transform' type='translate' values='0 0;4 2;8 6'
          keyTimes='0;0.25;1' calcMode='spline' keySplines='0 0 1 1;0.42 0 0.58 1'
          dur='500ms' begin='200ms' repeatCount='indefinite' fill='freeze'/>
        <path d='M0 0 H10' stroke='red'/></g>",
    );
    for (t, expected) in [(0.25, "4 2"), (0.625, "6 4"), (1., "8 6")] {
        assert!(
            sample(&svg, t)
                .unwrap()
                .contains(&format!("translate({expected})"))
        );
    }
}

#[test]
fn untrusted_markup_and_dangling_clip_references_are_rejected() {
    for fragment in [
        "<path d='M0 0' onload='alert(1)'/>",
        "<image href='file.svg'/>",
        "<path d='M0 0' fill='url(http://example.com/a)'/>",
        "<g clip-path='url(#missing)'><path d='M1 1'/></g>",
        "<script/>",
        "<g xmlns='urn:other'><path d='M0 0'/></g>",
        "<path d='M0 0'><animate attributeName='onclick' values='0;1' dur='1ms' fill='freeze'/></path>",
        "<g transform='translate(2 2)&quot; onclick=&quot;x'><path d='M0 0'/></g>",
    ] {
        assert!(sample(&icon(fragment), 0.).is_err(), "{fragment}");
    }
    let xml = format!(
        "<!DOCTYPE svg [<!ENTITY x 'M0 0'>]>{}",
        icon("<path d='&x;'/>")
    );
    assert!(sample(&xml, 0.).is_err());
}

#[test]
fn validates_inactive_keyframes_and_rejects_mixed_clocks() {
    for animation in [
        "values='1;0;NaN'",
        "values='1;0;1' keyTimes='0;0;1'",
        "values='1;0;1' calcMode='spline' keySplines='0 0 1 1;0 2 0 0'",
        "values='1;0' calcMode='paced'",
        "values='1;0' begin='click'",
    ] {
        let svg = icon(&format!(
            "<path d='M0 0'><animate attributeName='opacity' dur='10ms' fill='freeze' {animation}/></path>"
        ));
        assert!(sample(&svg, 0.).is_err(), "{animation}");
    }
    let svg = icon(
        "<path d='M0 0'>
        <animate attributeName='opacity' dur='10ms' fill='freeze' values='1;0'/>
        <animate attributeName='stroke-width' dur='20ms' fill='freeze' values='1;0'/></path>",
    );
    assert!(sample(&svg, 0.5).is_err());
}
