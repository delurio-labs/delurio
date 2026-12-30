//! The places of a flow's drawing are worked out off the thread that draws, once.

use std::sync::Arc;

use delurio_desktop::drawing;
use delurio_desktop_layout::{Graph, Kind, Node};
use gpui_kit::TestAppContext;

fn graph(width: u32) -> Arc<Graph> {
    let node = Node { id: "cart".to_owned(), kind: Kind::State(0), width, height: 58, last: false };
    Arc::new(Graph { nodes: vec![node], edges: vec![] })
}

#[gpui_kit::test]
async fn a_drawing_is_laid_out_in_the_background_and_kept(cx: &mut TestAppContext) {
    let laying = cx.update(|cx| drawing::lay(graph(186), cx));
    assert!(!laying.is_ready(), "the thread that draws does not wait for it");
    let laid = laying.await.expect("it can be laid out");
    assert_eq!((laid.nodes[0].x, laid.nodes[0].width), (24.0, 186.0));

    // the same graph, made anew
    let again = cx.update(|cx| drawing::lay(graph(186), cx));
    assert!(again.is_ready());
    assert!(Arc::ptr_eq(&again.await.expect("it is kept"), &laid));
    assert!(!cx.update(|cx| drawing::lay(graph(194), cx)).is_ready());
}
