use super::*;

#[test]
fn test_handing_off_blocks_new_work() {
    assert!(
        !handing_off(false, false, false),
        "the app accepts work while it is idle"
    );
    assert!(
        handing_off(true, false, false),
        "the app blocks work while the update helper starts"
    );
    assert!(
        handing_off(false, true, false),
        "the app blocks work while a relaunch starts"
    );
    assert!(
        handing_off(false, false, true),
        "the app blocks work while an install waits for busy work"
    );
}
