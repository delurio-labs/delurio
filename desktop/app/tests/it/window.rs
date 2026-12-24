use delurio_desktop::{folders, window::NAME};
// never `gpui_kit::*` here: it brings gpui-kit's `test` attribute in under the name of Rust's own
use gpui_kit::test::TestQueryExt as _;
use gpui_kit::{AppContext as _, Role, TestAppContext};

#[gpui_kit::test]
async fn opens_with_its_content_found_by_role_and_name(cx: &mut TestAppContext) {
    cx.update(delurio_desktop::init);
    let (window, _) = cx.update(|cx| folders::start(None, cx)).await.expect("a test window opens with no display");

    cx.update_window(window, |_, window, cx| {
        use gpui_kit::test::TestWindowExt as _;
        window.render_frame(cx);

        let mains = window.find_all_by_role(Role::Main);
        let names: Vec<_> = mains.iter().map(|main| main.label()).collect();
        assert_eq!(names, [Some(NAME)], "one main region, named");
        assert!(mains[0].visible(), "it is on screen: {:?}", mains[0]);
        assert_eq!(mains[0].bounds().size, window.viewport_size(), "it fills the window");
    })
    .expect("the window is still open");
}
