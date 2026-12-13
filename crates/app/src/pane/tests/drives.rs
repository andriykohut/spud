//! The drive picker: going to, mounting and ejecting drives.

use super::*;

/// A drive row as it reads with no details yet.
fn drive_row(drive: &Volume) -> String {
    format!("{} {} exfat ext", drive.name, short_path(&drive.root))
}

/// The drive picker's key line, as spud shows it.
const DRIVE_KEYS: &str = if cfg!(target_os = "macos") {
    "⏎ go · ⌘⏎ new tab · ⌘E eject"
} else {
    "Enter go · Ctrl+Enter new tab · Ctrl+E eject"
};

#[gpui_kit::test]
fn the_drive_picker_lists_the_drives_for_the_focused_pane(cx: &mut TestAppContext) {
    let dir = sample_dir("drive-list");
    let drives = drives_in(&dir, &["alpha", "beta"]);
    crate::drives::source::set_volumes(drives.clone());
    let mut ui = Ui::open_in(cx, dir.clone());
    ui.press("secondary-shift-d");
    assert_eq!(
        ui.drive_rows(),
        drives.iter().map(drive_row).collect::<Vec<_>>()
    );
    assert_eq!(
        ui.label_of("drive-picker"),
        "Go to a drive in the left pane"
    );
    assert_eq!(ui.label_of("drive-keys"), DRIVE_KEYS);
    ui.press("escape").press("tab secondary-shift-d");
    assert_eq!(
        ui.label_of("drive-picker"),
        "Go to a drive in the right pane"
    );
    ui.press("enter");
    let right = ui.cx.read(|cx| ui.other_pane.read(cx).dir().to_path_buf());
    assert_eq!(right, drives[0].root);
    assert_eq!(ui.left("pane-path"), dir.display().to_string());
    if cfg!(target_os = "macos") {
        ui.press("tab cmd-shift-c");
        assert_eq!(ui.drive_rows().len(), 2, "Finder's key opens it too");
    }
}

#[gpui_kit::test]
fn typing_in_the_drive_picker_keeps_the_drives_it_matches(cx: &mut TestAppContext) {
    let dir = sample_dir("drive-filter");
    // Only one name has an ö; any other letter may also be in the temp folder's path.
    let drives = drives_in(&dir, &["alpha", "fjörd"]);
    crate::drives::source::set_volumes(drives.clone());
    let mut ui = Ui::open_in(cx, dir);
    ui.press("secondary-shift-d").type_text("ö");
    assert_eq!(ui.drive_rows(), [drive_row(&drives[1])]);
}

#[gpui_kit::test]
fn enter_in_the_drive_picker_goes_to_the_drive_and_back_returns(cx: &mut TestAppContext) {
    let dir = sample_dir("drive-go");
    let drives = drives_in(&dir, &["alpha", "beta"]);
    crate::drives::source::set_volumes(drives.clone());
    let mut ui = Ui::open_in(cx, dir.clone());
    ui.press("secondary-shift-d").press("down enter");
    assert_eq!(ui.left("pane-path"), drives[1].root.display().to_string());
    assert_eq!(ui.drive_rows(), Vec::<String>::new());
    ui.press(BACK);
    assert_eq!(ui.left("pane-path"), dir.display().to_string());
}

#[gpui_kit::test]
fn the_new_tab_key_in_the_drive_picker_opens_the_drive_in_a_new_tab(cx: &mut TestAppContext) {
    let dir = sample_dir("drive-tab");
    let drives = drives_in(&dir, &["alpha"]);
    crate::drives::source::set_volumes(drives.clone());
    let mut ui = Ui::open_in(cx, dir.clone());
    ui.press("secondary-shift-d").press("secondary-enter");
    assert_eq!(ui.tabs().len(), 2);
    assert_eq!(ui.left("pane-path"), drives[0].root.display().to_string());
    ui.press("secondary-w");
    ui.cx
        .update(|cx| Store::set(&TABS, Value::Switch(false), cx));
    ui.press("secondary-shift-d");
    let keys = if cfg!(target_os = "macos") {
        "⏎ go · ⌘E eject"
    } else {
        "Enter go · Ctrl+E eject"
    };
    assert_eq!(ui.label_of("drive-keys"), keys);
    ui.press("secondary-enter");
    assert_eq!(ui.left("pane-path"), drives[0].root.display().to_string());
}

/// A drive row as it reads while the drive is being ejected.
fn ejecting_row(drive: &Volume) -> String {
    format!(
        "{} {} exfat ejecting… ext",
        drive.name,
        short_path(&drive.root)
    )
}

impl Ui<'_> {
    /// The folders of the left pane's tabs, in their order.
    fn tab_dirs(&self) -> Vec<PathBuf> {
        self.cx.read(|cx| {
            self.pane
                .read(cx)
                .tabs
                .iter()
                .map(|t| t.dir.clone())
                .collect()
        })
    }

    /// The right pane's folder.
    fn other_dir(&self) -> PathBuf {
        self.cx
            .read(|cx| self.other_pane.read(cx).dir().to_path_buf())
    }
}

/// [`drives_in`], with the first two drives on one device.
fn drives_on_one_device(dir: &Path) -> Vec<Volume> {
    let mut drives = drives_in(dir, &["alpha", "beta", "gamma"]);
    for (drive, device) in drives.iter_mut().zip(["d1", "d1", "d2"]) {
        drive.device = Some(device.into());
    }
    drives
}

#[gpui_kit::test]
fn ctrl_e_ejects_the_drive_after_taking_every_tab_off_it(cx: &mut TestAppContext) {
    let dir = sample_dir("drive-eject");
    let drives = drives_on_one_device(&dir);
    let sub = drives[0].root.join("sub");
    fs::create_dir(&sub).unwrap();
    crate::drives::source::set_volumes(drives.clone());
    crate::drives::source::hold_eject(&drives[0].root);
    let mut ui = Ui::open_in(cx, dir.clone());
    ui.go(&sub).press("secondary-t");
    ui.go(&drives[1].root).press("ctrl-tab");
    assert_eq!(ui.tab_dirs(), [sub.clone(), drives[1].root.clone()]);
    ui.press("secondary-shift-d").press("secondary-e");
    assert_eq!(
        ui.drive_rows(),
        [
            ejecting_row(&drives[0]),
            ejecting_row(&drives[1]),
            drive_row(&drives[2])
        ]
    );
    let home = std::env::home_dir().unwrap();
    assert_eq!(ui.tab_dirs(), [home.clone(), home]);
    assert_eq!(ui.other_dir(), ui.other);
    assert_eq!(crate::drives::source::ejected(), [drives[0].root.clone()]);
    ui.press("secondary-e");
    assert_eq!(
        crate::drives::source::ejected(),
        [drives[0].root.clone()],
        "ejecting it already"
    );
    crate::drives::source::set_volumes(drives[2..].to_vec());
    crate::drives::source::finish_eject(&drives[0].root, Ok(()));
    ui.wait();
    assert_eq!(ui.note(), "Ejected alpha and beta");
    assert_eq!(ui.drive_rows(), [drive_row(&drives[2])]);
    ui.press("escape").press(BACK);
    assert_eq!(ui.left("pane-path"), dir.display().to_string());
}

#[gpui_kit::test]
fn a_failed_eject_puts_every_tab_back_and_says_why(cx: &mut TestAppContext) {
    let dir = sample_dir("drive-eject-fail");
    let drives = drives_in(&dir, &["alpha"]);
    let sub = drives[0].root.join("sub");
    fs::create_dir(&sub).unwrap();
    fs::write(sub.join("one.txt"), "").unwrap();
    fs::write(sub.join("two.txt"), "").unwrap();
    crate::drives::source::set_volumes(drives.clone());
    crate::drives::source::hold_eject(&drives[0].root);
    let mut ui = Ui::open_in(cx, dir);
    ui.go(&sub).press("insert");
    ui.press("secondary-t");
    ui.go(&drives[0].root).press("insert").press("ctrl-tab");
    let before = ui.cx.read(|cx| ui.pane.read(cx).held(cx));
    let two = (
        Some(sub.join("two.txt")),
        Some(1),
        HashSet::from([sub.join("one.txt")]),
    );
    assert_eq!(before, two);
    let root = drives[0].root.clone();
    (ui.other_pane).update(ui.cx, |pane, cx| pane.go_to_place(root.clone(), false, cx));
    ui.wait();
    ui.press("secondary-shift-d").press("secondary-e");
    assert_eq!(ui.drive_rows(), [ejecting_row(&drives[0])]);
    assert_eq!(ui.other_dir(), std::env::home_dir().unwrap());
    crate::drives::source::finish_eject(
        &drives[0].root,
        Err("a program has a file open on it".into()),
    );
    ui.wait();
    assert_eq!(ui.other_dir(), root);
    assert_eq!(ui.tab_dirs(), [sub.clone(), root]);
    assert_eq!(ui.cx.read(|cx| ui.pane.read(cx).held(cx)), two);
    assert_eq!(
        ui.note(),
        "Couldn't eject alpha: a program has a file open on it"
    );
    assert_eq!(ui.drive_rows(), [drive_row(&drives[0])]);
    ui.press("escape").press("ctrl-tab");
    let hidden = ui.cx.read(|cx| ui.pane.read(cx).held(cx));
    assert_eq!(hidden.2, HashSet::from([sub]), "the hidden tab's mark");
}

#[gpui_kit::test]
fn a_tab_whose_folder_went_with_a_failed_eject_stays_home(cx: &mut TestAppContext) {
    let dir = sample_dir("drive-eject-half");
    let drives = drives_in(&dir, &["alpha"]);
    let root = drives[0].root.clone();
    crate::drives::source::set_volumes(drives);
    crate::drives::source::hold_eject(&root);
    let mut ui = Ui::open_in(cx, dir);
    ui.go(&root).press("secondary-t").press("secondary-shift-d");
    ui.press("secondary-e");
    fs::remove_dir(&root).unwrap();
    crate::drives::source::finish_eject(&root, Err("target is busy".into()));
    ui.wait();
    let home = std::env::home_dir().unwrap();
    assert_eq!(ui.tab_dirs(), [home.clone(), home]);
    assert_eq!(ui.note(), "Couldn't eject alpha: target is busy");
}

#[gpui_kit::test]
fn enter_on_a_drive_being_ejected_does_nothing(cx: &mut TestAppContext) {
    let dir = sample_dir("drive-eject-enter");
    let drives = drives_in(&dir, &["alpha"]);
    crate::drives::source::set_volumes(drives.clone());
    crate::drives::source::hold_eject(&drives[0].root);
    let mut ui = Ui::open_in(cx, dir.clone());
    ui.press("secondary-shift-d").press("secondary-e");
    ui.press("enter").press("secondary-enter");
    assert_eq!(ui.tab_dirs(), [dir]);
    assert_eq!(ui.drive_rows(), [ejecting_row(&drives[0])]);
}

#[gpui_kit::test]
fn a_picker_opened_during_an_eject_lists_the_drives(cx: &mut TestAppContext) {
    let dir = sample_dir("drive-eject-reopen");
    let drives = drives_in(&dir, &["alpha", "beta"]);
    crate::drives::source::set_volumes(drives.clone());
    crate::drives::source::hold_eject(&drives[0].root);
    let mut ui = Ui::open_in(cx, dir);
    ui.press("secondary-shift-d").press("secondary-e");
    ui.press("escape").press("secondary-shift-d");
    assert_eq!(
        ui.drive_rows(),
        [ejecting_row(&drives[0]), drive_row(&drives[1])]
    );
}

#[gpui_kit::test]
fn a_share_that_never_lets_go_doesnt_stop_the_list(cx: &mut TestAppContext) {
    let dir = sample_dir("drive-eject-share");
    let mut drives = drives_in(&dir, &["alpha", "delta"]);
    drives[0].kind = Kind::Network;
    crate::drives::source::set_volumes(drives[..1].to_vec());
    crate::drives::source::hold_eject(&drives[0].root);
    let mut ui = Ui::open_in(cx, dir);
    ui.press("secondary-shift-d").press("secondary-e");
    crate::drives::source::set_volumes(drives.clone());
    ui.tick();
    assert_eq!(ui.drive_rows()[1..], [drive_row(&drives[1])]);
}

#[gpui_kit::test]
fn the_drive_with_the_home_folder_cant_be_ejected(cx: &mut TestAppContext) {
    let dir = sample_dir("drive-eject-home");
    let home = std::env::home_dir().unwrap();
    let mut drives = drives_in(&dir, &["alpha"]);
    drives[0].root = home;
    crate::drives::source::set_volumes(drives);
    let mut ui = Ui::open_in(cx, dir.clone());
    ui.press("secondary-shift-d").press("secondary-e");
    assert_eq!(ui.note(), "alpha can't be ejected");
    assert_eq!(crate::drives::source::ejected(), Vec::<PathBuf>::new());
    assert_eq!(ui.tab_dirs(), [dir]);
}

#[gpui_kit::test]
fn a_tab_taken_elsewhere_during_an_eject_stays_there(cx: &mut TestAppContext) {
    let dir = sample_dir("drive-eject-elsewhere");
    let [elsewhere, also] = ["elsewhere", "also"].map(|name| dir.join(name));
    fs::create_dir(&elsewhere).unwrap();
    fs::create_dir(&also).unwrap();
    let drives = drives_in(&dir, &["alpha"]);
    crate::drives::source::set_volumes(drives.clone());
    crate::drives::source::hold_eject(&drives[0].root);
    let mut ui = Ui::open_in(cx, dir);
    ui.go(&drives[0].root).press("secondary-t");
    ui.press("secondary-shift-d").press("secondary-e");
    ui.go(&elsewhere).press("escape").press("ctrl-tab");
    ui.go(&also);
    // The second tab, hidden, is elsewhere too.
    crate::drives::source::finish_eject(&drives[0].root, Err("it's busy".into()));
    ui.wait();
    assert_eq!(ui.tab_dirs(), [also, elsewhere]);
    assert_eq!(ui.note(), "Couldn't eject alpha: it's busy");
}

/// A stick at the right pane's folder.
fn other_drive(ui: &Ui) -> Volume {
    Volume {
        root: ui.other.clone(),
        letter: None,
        name: "stick".into(),
        kind: Kind::External,
        file_system: Some("exfat".into()),
        offline: false,
        device: None,
        mounted: true,
    }
}

#[gpui_kit::test]
fn ctrl_e_waits_while_a_job_uses_the_drive(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "eject-job");
    let stick = other_drive(&ui);
    crate::drives::source::set_volumes(vec![stick.clone()]);
    fs::write(ui.other.join("a.txt"), "old").unwrap();
    ui.press("down alt-c enter");
    assert!(ui.shows("jobs-strip"));
    ui.press("secondary-shift-d").press("secondary-e");
    let key = if cfg!(target_os = "macos") {
        "⌘J"
    } else {
        "Ctrl+J"
    };
    assert_eq!(ui.note(), format!("stick is in use by 1 job ({key})"));
    assert_eq!(ui.other_dir(), ui.other);
    assert_eq!(crate::drives::source::ejected(), Vec::<PathBuf>::new());
    // The second key puts the keyboard back in the pane.
    ui.press("escape").press("secondary-j delete secondary-j");
    ui.press("secondary-shift-d").press("secondary-e");
    assert_eq!(crate::drives::source::ejected(), [stick.root]);
}

#[gpui_kit::test]
fn a_job_elsewhere_doesnt_hold_up_an_eject(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "eject-job-elsewhere");
    // Inside a folder, so the listing the keys move through stays as it is.
    let drives = drives_in(&ui.dir.join("dir"), &["zulu"]);
    crate::drives::source::set_volumes(drives.clone());
    fs::write(ui.other.join("a.txt"), "old").unwrap();
    ui.press("down alt-c enter");
    assert!(ui.shows("jobs-strip"), "a clash left to settle");
    ui.press("secondary-shift-d").press("secondary-e");
    assert_eq!(crate::drives::source::ejected(), [drives[0].root.clone()]);
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_failed_job_doesnt_hold_up_an_eject(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt as _;
    let mut ui = Ui::open(cx, "eject-failed-job");
    let stick = other_drive(&ui);
    crate::drives::source::set_volumes(vec![stick.clone()]);
    let unreadable = fs::Permissions::from_mode(0o000);
    fs::set_permissions(ui.dir.join("a.txt"), unreadable).unwrap();
    ui.press("down alt-c enter");
    assert!(ui.shows("jobs-strip"), "the failed job stays listed");
    ui.press("secondary-shift-d").press("secondary-e");
    assert_eq!(crate::drives::source::ejected(), [stick.root]);
}

#[gpui_kit::test]
fn a_device_in_use_names_every_drive_and_job(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "eject-in-use");
    let twin_dir = ui.dir.join("dir").join("twin");
    fs::create_dir(&twin_dir).unwrap();
    let mut stick = other_drive(&ui);
    stick.device = Some("d1".into());
    let mut twin = stick.clone();
    (twin.root, twin.name) = (twin_dir, "twin".into());
    crate::drives::source::set_volumes(vec![stick, twin]);
    fs::write(ui.other.join("a.txt"), "old").unwrap();
    fs::write(ui.other.join("b.txt"), "old").unwrap();
    ui.press("down alt-c enter").press("down alt-c enter");
    ui.press("secondary-shift-d").press("secondary-e");
    let key = if cfg!(target_os = "macos") {
        "⌘J"
    } else {
        "Ctrl+J"
    };
    assert_eq!(
        ui.note(),
        format!("stick and twin are in use by 2 jobs ({key})")
    );
}

#[gpui_kit::test]
fn internal_and_offline_drives_say_why_they_dont_eject(cx: &mut TestAppContext) {
    let dir = sample_dir("drive-eject-not");
    let mut drives = drives_in(&dir, &["alpha"]);
    drives[0].kind = Kind::Internal;
    let share = Volume {
        root: dir.join("share"),
        letter: Some('Z'),
        name: "nas/backup".into(),
        kind: Kind::Network,
        file_system: None,
        offline: true,
        device: None,
        mounted: true,
    };
    drives.push(share);
    crate::drives::source::set_volumes(drives.clone());
    let mut ui = Ui::open_in(cx, dir.clone());
    ui.press("secondary-shift-d").press("secondary-e");
    assert_eq!(ui.note(), "alpha can't be ejected");
    ui.press("down secondary-e");
    assert_eq!(ui.note(), "nas/backup (Z:) isn't connected");
    assert_eq!(crate::drives::source::ejected(), Vec::<PathBuf>::new());
    assert_eq!(ui.left("pane-path"), dir.display().to_string());
}

#[gpui_kit::test]
fn a_mapped_drive_that_doesnt_answer_isnt_disconnected(cx: &mut TestAppContext) {
    let dir = sample_dir("drive-eject-silent");
    let mut drives = drives_in(&dir, &["silent"]);
    drives[0].letter = Some('Z');
    drives[0].kind = Kind::Network;
    crate::drives::source::set_volumes(drives.clone());
    crate::drives::source::set_details(&drives[0].root, Details::Unreachable);
    let mut ui = Ui::open_in(cx, dir);
    ui.press("secondary-shift-d").press("secondary-e");
    assert_eq!(ui.note(), "silent (Z:) isn't connected");
    assert_eq!(crate::drives::source::ejected(), Vec::<PathBuf>::new());
}

#[gpui_kit::test]
fn a_mounted_share_or_a_stick_that_doesnt_answer_is_ejected(cx: &mut TestAppContext) {
    let dir = sample_dir("drive-eject-dead");
    let mut drives = drives_in(&dir, &["dead", "raw"]);
    drives[0].kind = Kind::Network;
    drives[1].letter = Some('E');
    for drive in &drives {
        crate::drives::source::set_details(&drive.root, Details::Unreachable);
    }
    crate::drives::source::set_volumes(drives.clone());
    let mut ui = Ui::open_in(cx, dir);
    ui.press("secondary-shift-d").press("secondary-e");
    assert_eq!(ui.note(), "Ejected dead");
    ui.press("secondary-e");
    assert_eq!(ui.note(), "Ejected raw (E:)");
}

#[gpui_kit::test]
fn the_list_waits_for_an_eject_to_finish(cx: &mut TestAppContext) {
    let dir = sample_dir("drive-eject-list");
    let drives = drives_in(&dir, &["alpha", "delta"]);
    crate::drives::source::set_volumes(drives[..1].to_vec());
    crate::drives::source::hold_eject(&drives[0].root);
    let mut ui = Ui::open_in(cx, dir);
    ui.press("secondary-shift-d").press("secondary-e");
    crate::drives::source::set_volumes(drives.clone());
    ui.tick();
    assert_eq!(ui.drive_rows(), [ejecting_row(&drives[0])]);
    crate::drives::source::set_volumes(drives[1..].to_vec());
    crate::drives::source::finish_eject(&drives[0].root, Ok(()));
    ui.tick();
    assert_eq!(ui.drive_rows(), [drive_row(&drives[1])]);
}

#[gpui_kit::test]
fn a_drive_plugged_in_or_pulled_while_the_picker_is_open_shows_or_drops_within_a_second(
    cx: &mut TestAppContext,
) {
    let dir = sample_dir("drive-live");
    let drives = drives_in(&dir, &["alpha", "beta"]);
    crate::drives::source::set_volumes(drives[..1].to_vec());
    let mut ui = Ui::open_in(cx, dir);
    ui.press("secondary-shift-d");
    assert_eq!(ui.drive_rows(), [drive_row(&drives[0])]);
    crate::drives::source::set_volumes(drives.clone());
    ui.tick();
    assert_eq!(
        ui.drive_rows(),
        drives.iter().map(drive_row).collect::<Vec<_>>()
    );
    crate::drives::source::set_volumes(drives[1..].to_vec());
    ui.tick();
    assert_eq!(ui.drive_rows(), [drive_row(&drives[1])]);
}

#[gpui_kit::test]
fn a_slow_drive_never_holds_the_picker_and_shows_its_details_when_they_arrive(
    cx: &mut TestAppContext,
) {
    let dir = sample_dir("drive-slow");
    let drives = drives_in(&dir, &["alpha", "beta"]);
    crate::drives::source::set_volumes(drives.clone());
    crate::drives::source::hold(&drives[1].root);
    let space = Details::Ready {
        label: None,
        file_system: Some("exfat".into()),
        space: Some(Space {
            free: 1536,
            total: 4096,
        }),
    };
    let mut ui = Ui::open_in(cx, dir);
    ui.press("secondary-shift-d");
    assert_eq!(
        ui.drive_rows(),
        drives.iter().map(drive_row).collect::<Vec<_>>()
    );
    ui.type_text("alp").press("enter");
    assert_eq!(ui.left("pane-path"), drives[0].root.display().to_string());
    ui.press("secondary-shift-d");
    crate::drives::source::set_details(&drives[1].root, space);
    ui.wait();
    let with_space = format!(
        "beta {} exfat 1.5k free of 4.0k ext",
        short_path(&drives[1].root)
    );
    assert_eq!(ui.drive_rows()[1], with_space);
}

#[gpui_kit::test]
fn the_cursor_stays_on_its_drive_when_the_list_changes(cx: &mut TestAppContext) {
    let dir = sample_dir("drive-cursor");
    let drives = drives_in(&dir, &["alpha", "beta", "gamma"]);
    crate::drives::source::set_volumes(drives[1..].to_vec());
    let mut ui = Ui::open_in(cx, dir);
    ui.press("secondary-shift-d").press("down");
    crate::drives::source::set_volumes(drives.clone());
    ui.tick();
    ui.press("enter");
    assert_eq!(ui.left("pane-path"), drives[2].root.display().to_string());
}

#[gpui_kit::test]
fn a_highlighted_drive_that_goes_away_leaves_the_cursor_on_one_still_there(
    cx: &mut TestAppContext,
) {
    let dir = sample_dir("drive-gone");
    let drives = drives_in(&dir, &["alpha", "beta", "gamma"]);
    crate::drives::source::set_volumes(drives.clone());
    let mut ui = Ui::open_in(cx, dir);
    ui.press("secondary-shift-d").press("down");
    crate::drives::source::set_volumes(vec![drives[0].clone(), drives[2].clone()]);
    ui.tick();
    ui.press("enter");
    assert_eq!(ui.left("pane-path"), drives[2].root.display().to_string());
}

#[gpui_kit::test]
fn enter_on_a_drive_with_no_disc_says_so(cx: &mut TestAppContext) {
    let dir = sample_dir("drive-no-disc");
    let dvd = Volume {
        root: dir.join("dvd"),
        letter: Some('F'),
        name: String::new(),
        kind: Kind::Disc,
        file_system: None,
        offline: false,
        device: None,
        mounted: true,
    };
    crate::drives::source::set_volumes(vec![dvd.clone()]);
    crate::drives::source::set_details(&dvd.root, Details::NoMedia);
    let mut ui = Ui::open_in(cx, dir.clone());
    ui.press("secondary-shift-d");
    assert_eq!(ui.drive_rows(), ["F: no disc disc"]);
    ui.press("enter");
    assert_eq!(ui.note(), "No disc in F:");
    assert_eq!(ui.left("pane-path"), dir.display().to_string());
}

#[gpui_kit::test]
fn the_drive_and_bookmark_pickers_fit_a_narrow_window_at_any_text_size(cx: &mut TestAppContext) {
    let dir = sample_dir("drive-narrow");
    crate::drives::source::set_volumes(drives_in(&dir, &["alpha"]));
    let settings = format!(
        "[look]\ntext_size = 20\n{}",
        bookmarks_table(&[("here", &dir)])
    );
    let mut ui = Ui::open_in_set(cx, dir, &settings);
    ui.resize(600.);
    for (keys, id) in [
        ("secondary-shift-d", "drive-picker"),
        ("secondary-b", "bookmark-picker"),
    ] {
        ui.press(keys);
        let picker = ui.label_bounds(id);
        assert!(
            picker.left() >= px(0.) && picker.right() <= px(600.),
            "{id}: {picker:?}"
        );
        ui.press("escape");
    }
}

/// A stick that isn't mounted, at `/dev/sdb1`.
fn unmounted_stick() -> Volume {
    Volume {
        root: "/dev/sdb1".into(),
        letter: None,
        name: "KINGSTON".into(),
        kind: Kind::External,
        file_system: Some("exfat".into()),
        offline: false,
        device: Some("sdb".into()),
        mounted: false,
    }
}

#[gpui_kit::test]
fn enter_on_a_drive_that_isnt_mounted_mounts_it_and_goes_there(cx: &mut TestAppContext) {
    let dir = sample_dir("drive-mount");
    let alpha = dir.join("alpha");
    fs::create_dir(&alpha).unwrap();
    let stick = unmounted_stick();
    crate::drives::source::set_volumes(vec![stick.clone()]);
    crate::drives::source::set_mount(&stick.root, Ok(alpha.clone()));
    let space = Details::Ready {
        label: None,
        file_system: None,
        space: Some(Space {
            free: 1536,
            total: 4096,
        }),
    };
    crate::drives::source::set_details(&stick.root, space);
    let mut ui = Ui::open_in(cx, dir);
    ui.press("secondary-shift-d");
    assert_eq!(
        ui.drive_rows(),
        ["KINGSTON /dev/sdb1 exfat not mounted ext"]
    );
    ui.press("enter");
    assert_eq!(ui.tab_dirs(), [alpha]);
    assert_eq!(ui.drive_rows(), Vec::<String>::new());
}

#[gpui_kit::test]
fn ctrl_enter_mounts_a_drive_into_a_new_tab(cx: &mut TestAppContext) {
    let dir = sample_dir("drive-mount-tab");
    let alpha = dir.join("alpha");
    fs::create_dir(&alpha).unwrap();
    let stick = unmounted_stick();
    crate::drives::source::set_volumes(vec![stick.clone()]);
    crate::drives::source::set_mount(&stick.root, Ok(alpha.clone()));
    let mut ui = Ui::open_in(cx, dir.clone());
    ui.press("secondary-shift-d").press("secondary-enter");
    assert_eq!(ui.tab_dirs(), [dir, alpha]);
}

#[gpui_kit::test]
fn a_drive_that_wont_mount_says_why(cx: &mut TestAppContext) {
    let dir = sample_dir("drive-no-mount");
    let stick = unmounted_stick();
    crate::drives::source::set_volumes(vec![stick.clone()]);
    crate::drives::source::set_mount(
        &stick.root,
        Err("Not authorized to perform operation".into()),
    );
    let mut ui = Ui::open_in(cx, dir.clone());
    ui.press("secondary-shift-d").press("enter");
    assert_eq!(
        ui.note(),
        "Couldn't mount KINGSTON: Not authorized to perform operation"
    );
    assert_eq!(ui.tab_dirs(), [dir]);
}

#[gpui_kit::test]
fn a_disc_put_in_while_the_picker_is_open_shows_within_a_second(cx: &mut TestAppContext) {
    let dir = sample_dir("drive-disc-in");
    let drives = drives_in(&dir, &["dvd"]);
    crate::drives::source::set_volumes(drives.clone());
    crate::drives::source::set_details(&drives[0].root, Details::NoMedia);
    let mut ui = Ui::open_in(cx, dir);
    ui.press("secondary-shift-d");
    let empty = format!("dvd {} exfat no disc ext", short_path(&drives[0].root));
    assert_eq!(ui.drive_rows(), [empty]);
    let disc = Details::Ready {
        label: None,
        file_system: Some("exfat".into()),
        space: None,
    };
    crate::drives::source::set_details(&drives[0].root, disc);
    ui.tick();
    assert_eq!(ui.drive_rows(), [drive_row(&drives[0])]);
    ui.press("enter");
    assert_eq!(ui.left("pane-path"), drives[0].root.display().to_string());
}

#[gpui_kit::test]
fn enter_on_an_offline_drive_tries_it_and_says_when_it_isnt_there(cx: &mut TestAppContext) {
    let dir = sample_dir("drive-offline");
    let share = Volume {
        root: dir.join("not-connected"),
        letter: Some('Z'),
        name: "nas/backup".into(),
        kind: Kind::Network,
        file_system: None,
        offline: true,
        device: None,
        mounted: true,
    };
    crate::drives::source::set_volumes(vec![share.clone()]);
    let mut ui = Ui::open_in(cx, dir.clone());
    ui.press("secondary-shift-d");
    assert_eq!(ui.drive_rows(), ["Z: nas/backup offline net"]);
    ui.press("enter");
    assert_eq!(
        ui.note(),
        format!("{} isn't there", short_path(&share.root))
    );
    assert_eq!(ui.left("pane-path"), dir.display().to_string());
}

#[gpui_kit::test]
fn enter_on_an_offline_drive_says_why_it_doesnt_connect(cx: &mut TestAppContext) {
    let dir = sample_dir("drive-connect");
    let mut drives = drives_in(&dir, &["nas"]);
    drives[0].letter = Some('Z');
    drives[0].kind = Kind::Network;
    drives[0].offline = true;
    crate::drives::source::set_volumes(drives.clone());
    crate::drives::source::set_mount(
        &drives[0].root,
        Err("The network name cannot be found".into()),
    );
    let mut ui = Ui::open_in(cx, dir.clone());
    ui.press("secondary-shift-d").press("enter");
    assert_eq!(
        ui.note(),
        "Couldn't connect nas (Z:): The network name cannot be found"
    );
    assert_eq!(ui.left("pane-path"), dir.display().to_string());
}

#[gpui_kit::test]
fn a_share_ejected_and_listed_again_offline_is_highlighted(cx: &mut TestAppContext) {
    let dir = sample_dir("drive-again");
    let mut drives = drives_in(&dir, &["alpha", "nas"]);
    drives[1].letter = Some('Z');
    drives[1].kind = Kind::Network;
    crate::drives::source::set_volumes(drives.clone());
    let mut ui = Ui::open_in(cx, dir);
    ui.press("secondary-shift-d")
        .type_text("nas")
        .press("secondary-e");
    assert_eq!(ui.note(), "Ejected nas (Z:)");
    drives[1].offline = true;
    crate::drives::source::set_volumes(drives.clone());
    ui.tick();
    ui.press("enter");
    assert_eq!(ui.left("pane-path"), drives[1].root.display().to_string());
}

#[gpui_kit::test]
fn overlays_stay_open_while_another_app_is_in_front(cx: &mut TestAppContext) {
    let dir = sample_dir("overlays-away");
    let drives = drives_in(&dir, &["alpha"]);
    crate::drives::source::set_volumes(drives.clone());
    let marked = dir.join("dir");
    let settings = bookmarks_table(&[("marked", &marked)]);
    let mut ui = Ui::open_in_set(cx, dir.clone(), &settings);
    ui.activate();
    ui.press("secondary-shift-d").switch_away_and_back();
    ui.press("enter");
    assert_eq!(ui.left("pane-path"), drives[0].root.display().to_string());
    ui.press("secondary-b").switch_away_and_back();
    ui.press("enter");
    assert_eq!(ui.left("pane-path"), marked.display().to_string());
    ui.go(&dir);
    ui.press("secondary-p").type_text("alph");
    ui.switch_away_and_back().type_text("a/");
    assert!(ui.counts("1 of 8"), "{}", ui.label_of("finder-count"));
    // The first one clears what's typed.
    ui.press("escape").press("escape");
    ui.press("secondary-shift-p").type_text("nf");
    ui.switch_away_and_back().press("enter");
    assert!(ui.left_bounds("pane-bar").is_some(), "the new folder bar");
}

#[gpui_kit::test]
fn the_drive_list_goes_on_while_another_app_is_in_front(cx: &mut TestAppContext) {
    let dir = sample_dir("drives-away");
    let drives = drives_in(&dir, &["alpha", "delta"]);
    crate::drives::source::set_volumes(drives[..1].to_vec());
    let mut ui = Ui::open_in(cx, dir);
    ui.activate().press("secondary-shift-d").switch_away();
    crate::drives::source::set_volumes(drives.clone());
    ui.tick();
    assert_eq!(
        ui.drive_rows(),
        [drive_row(&drives[0]), drive_row(&drives[1])]
    );
}

#[gpui_kit::test]
fn a_drive_whose_folder_has_a_space_goes_to_exactly_that_folder(cx: &mut TestAppContext) {
    let dir = sample_dir("drive-spaced");
    let drives = drives_in(&dir, &["My Stick"]);
    crate::drives::source::set_volumes(drives.clone());
    let mut ui = Ui::open_in(cx, dir);
    ui.press("secondary-shift-d").press("enter");
    let here = ui.cx.read(|cx| ui.pane.read(cx).dir().to_path_buf());
    assert_eq!(here, drives[0].root);
}

#[gpui_kit::test]
fn the_drive_keys_do_nothing_from_a_name_field_or_a_prompt(cx: &mut TestAppContext) {
    let dir = sample_dir("drive-field");
    crate::drives::source::set_volumes(drives_in(&dir, &["alpha"]));
    // The cursor starts on the folder `alpha`, which F2 renames and Shift+Delete asks about.
    let mut ui = Ui::open_in(cx, dir);
    let keys = if cfg!(target_os = "macos") {
        "secondary-shift-d cmd-shift-c"
    } else {
        "secondary-shift-d"
    };
    for opens in ["f2", "secondary-l", "secondary-shift-n", "shift-delete"] {
        ui.press(opens).press(keys);
        assert_eq!(ui.drive_rows(), Vec::<String>::new(), "{opens}");
        ui.press("escape");
    }
}

#[gpui_kit::test]
fn go_to_a_drive_can_be_given_a_key_and_run_from_the_palette(cx: &mut TestAppContext) {
    let dir = sample_dir("drive-commands");
    crate::drives::source::set_volumes(drives_in(&dir, &["alpha"]));
    let mut ui = Ui::open_in_set(cx, dir, "[keys]\ngo_to_a_drive = \"F9\"\n");
    ui.press("f9");
    assert_eq!(ui.drive_rows().len(), 1);
    ui.press("escape secondary-shift-p")
        .type_text("go to a drive")
        .press("enter");
    assert_eq!(ui.drive_rows().len(), 1);
}
