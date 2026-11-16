//! Serde behaviour of the generated bindings (no browser needed).

use sable_cdp::{
    Command, Event,
    cdp::{dom, input, page},
};

#[test]
fn optional_fields_are_omitted() {
    let p = page::NavigateParams::new("https://example.com".into());
    assert_eq!(
        serde_json::to_string(&p).unwrap(),
        r#"{"url":"https://example.com"}"#
    );
    assert_eq!(page::NavigateParams::METHOD, "Page.navigate");
}

#[test]
fn enums_use_wire_names_and_tolerate_unknown_values() {
    let t = input::DispatchMouseEventParamsType::MouseMoved;
    assert_eq!(serde_json::to_string(&t).unwrap(), r#""mouseMoved""#);
    let back: input::DispatchMouseEventParamsType =
        serde_json::from_str(r#""mousePressed""#).unwrap();
    assert_eq!(back, input::DispatchMouseEventParamsType::MousePressed);

    // A value from a future Chrome must not break decoding.
    let unknown: dom::PseudoType = serde_json::from_str(r#""some-future-pseudo""#).unwrap();
    assert_eq!(
        unknown,
        dom::PseudoType::Unrecognized("some-future-pseudo".into())
    );
    assert_eq!(
        serde_json::to_string(&unknown).unwrap(),
        r#""some-future-pseudo""#
    );
}

#[test]
fn recursive_types_decode() {
    let json = r##"{"nodeId":1,"backendNodeId":2,"nodeType":9,"nodeName":"#document","localName":"","nodeValue":"",
        "contentDocument":{"nodeId":3,"backendNodeId":4,"nodeType":9,"nodeName":"#document","localName":"","nodeValue":""}}"##;
    let n: dom::Node = serde_json::from_str(json).unwrap();
    assert_eq!(n.content_document.unwrap().node_id, 3);
}

#[test]
fn events_carry_method_names() {
    assert_eq!(page::LoadEventFiredEvent::METHOD, "Page.loadEventFired");
    let e: page::LoadEventFiredEvent = serde_json::from_str(r#"{"timestamp":12.5}"#).unwrap();
    assert_eq!(e.timestamp, 12.5);
}
