//! One secondary editor can own a named version while the main window keeps
//! the working edit or another named version. Never save the secondary master.
use super::*;

impl Named {
    pub(crate) fn set_peer(&mut self, peer: Option<&str>) {
        if self.peer.as_deref() == peer {
            return;
        }
        if self.peer.is_some() {
            if self.branch.is_some() {
                self.refresh_after_branch = true;
            } else if self.paste.is_none() {
                self.book = None;
            }
        }
        self.peer = peer.map(str::to_owned);
    }
}

impl Editor {
    pub(crate) fn open_copy_window(
        &self,
        name: &str,
        ctx: egui::Context,
        rs: Option<(eframe::egui_wgpu::RenderState, adjust::Slot)>,
        prefs: &desk::CameraPrefs,
    ) -> Result<Self> {
        if self.named.separate || !self.can_edit_shared() || self.named.paste.is_some() {
            return Err("Finish the current tool or review before opening another version.".into());
        }
        if self.named.editing_name() == Some(name) {
            return Err("This version is already open. Use Live preview for a shared view.".into());
        }
        let prior = self
            .named
            .book
            .as_ref()
            .ok_or("Open Named versions first.")?;
        let current = Book::snapshot(&desk::db()?, &Book::key(&self.file, self.stamp), true)?;
        let recipe = current
            .items
            .get(name)
            .ok_or("The version was removed or renamed.")?;
        if prior.ids.get(name) != current.ids.get(name)
            || prior.items.get(name) != Some(recipe)
            || prior.papers.get(name) != current.papers.get(name)
        {
            return Err("The selected version changed. Reopen the photo to refresh it.".into());
        }
        let mut child = Self::open_document(
            self.file.clone(),
            ctx,
            rs,
            Vec::new(),
            prefs,
            &self.defaults,
            Some((self, recipe)),
            None,
        )?;
        child.named.book = Some(current);
        child.named_action(Action::Edit(name.to_owned()))?;
        child.named.separate = true;
        child.copied = self.copied.clone();
        Ok(child)
    }
}

impl Editor {
    pub(crate) fn version_window_menu(&mut self, ui: &mut egui::Ui) {
        if self.named.book.is_none() {
            match desk::db()
                .and_then(|db| Book::snapshot(&db, &Book::key(&self.file, self.stamp), true))
            {
                Ok(book) => self.named.book = Some(book),
                Err(message) => {
                    ui.label(message);
                    return;
                }
            }
        }
        let book = self.named.book.as_ref().unwrap();
        if book.items.is_empty() {
            ui.label("Save a copy in History > Named versions first.");
        }
        for label in book.items.keys() {
            let current = self.named.editing_name() == Some(label);
            if ui.add_enabled(!current, egui::Button::new(label)).clicked() {
                self.named.window_request = Some(label.clone());
                ui.close_menu();
            }
        }
    }

    pub(crate) fn start_window_smoke(&mut self) {
        let home =
            PathBuf::from(std::env::var_os("GRAINSTRIDE_DATA_HOME").expect("isolated profile"));
        assert!(
            self.file
                .canonicalize()
                .unwrap()
                .starts_with(home.canonicalize().unwrap())
        );
        let mut book = Book::default();
        for (label, ev) in [("Light", 0.5), ("Dark", -0.5)] {
            let mut r = self.recipe.clone();
            r.exposure = ev;
            book.items.insert(label.into(), r);
        }
        book.commit(&Book::default(), &self.file, self.stamp, self.photo_id)
            .unwrap();
        self.named.book = Some(book);
        self.named_action(Action::Edit("Light".into())).unwrap();
        self.named.window_request = Some("Dark".into());
    }
}

#[test]
#[ignore = "Use an isolated profile and public Nikon sample"]
fn independent_copy_windows_share_decode_and_save_in_both_orders() {
    let Some(home) = std::env::var_os("GRAINSTRIDE_DATA_HOME") else {
        return;
    };
    let dir = PathBuf::from(home).join(format!("copy-window-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let sample = std::fs::read("samples/Nikon D40X.NEF").unwrap();
    let tick = |ctx: &egui::Context, editor: &mut Editor| {
        let mut closed = false;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(920., 550.),
                )),
                ..Default::default()
            },
            |ctx| closed |= editor.tick(ctx),
        );
        closed
    };
    let wait = |ctx: &egui::Context, editor: &mut Editor| {
        let limit = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while !editor.settled_for_test() {
            assert!(!tick(ctx, editor));
            assert!(std::time::Instant::now() < limit, "{}", editor.status);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    };
    for child_first in [true, false] {
        let path = dir.join(format!("portrait-{child_first}.NEF"));
        std::fs::write(&path, &sample).unwrap();
        let ctx = egui::Context::default();
        let second = egui::Context::default();
        let mut main = Editor::new(
            path.clone(),
            ctx.clone(),
            None,
            vec![],
            &Default::default(),
            &Default::default(),
        )
        .unwrap();
        wait(&ctx, &mut main);
        let mut book = Book::default();
        for (name, ev) in [("Warm", 0.5), ("Cool", -0.25)] {
            let mut r = main.recipe.clone();
            r.exposure = ev;
            book.items.insert(name.into(), r);
        }
        book.commit(&Book::default(), &path, main.stamp, main.photo_id)
            .unwrap();
        let ids = book.ids.clone();
        main.named.book = Some(book);
        main.recipe.exposure = 0.427;
        let master = main.recipe.clone();
        main.named_action(Action::Edit("Warm".into())).unwrap();
        assert!(
            main.open_copy_window("Warm", second.clone(), None, &Default::default())
                .is_err()
        );
        let mut child = main
            .open_copy_window("Cool", second.clone(), None, &Default::default())
            .unwrap();
        main.named.set_peer(Some("Cool"));
        wait(&second, &mut child);
        assert!(Arc::ptr_eq(
            main.original.as_ref().unwrap(),
            child.original.as_ref().unwrap()
        ));
        assert!(main.named_action(Action::Remove("Cool".into())).is_err());
        assert!(child.save().is_err());
        assert_eq!(main.recipe.exposure, 0.5);
        assert_eq!(child.recipe.exposure, -0.25);
        main.recipe.exposure = 1.25;
        child.recipe.exposure = -1.5;
        let mut nav = crate::browser_ui::Navigation::new(ctx.clone());
        let save_main = |e: &mut Editor| {
            e.roll.done = true;
            assert!(!tick(&ctx, e));
            assert!(e.named.branch.is_none(), "{}", e.status);
            assert!(e.recipe == master);
        };
        let save_child = |e: &mut Editor| {
            e.roll.done = true;
            assert!(tick(&second, e), "{}", e.status);
            assert!(!e.saved);
        };
        if child_first {
            save_child(&mut child);
            nav.collect_saved_settings(&mut child);
            nav.check_previous(&path, "Cool", -1.5);
            main.named.set_peer(None);
            save_main(&mut main);
            nav.collect_saved_settings(&mut main);
            nav.check_previous(&path, "Warm", 1.25);
        } else {
            save_main(&mut main);
            nav.collect_saved_settings(&mut main);
            nav.check_previous(&path, "Warm", 1.25);
            save_child(&mut child);
            nav.collect_saved_settings(&mut child);
            nav.check_previous(&path, "Cool", -1.5);
            main.named.set_peer(None);
        }
        let stored =
            Book::snapshot(&desk::db().unwrap(), &Book::key(&path, main.stamp), false).unwrap();
        assert_eq!(stored.ids, ids);
        assert_eq!(stored.items["Warm"].exposure, 1.25);
        assert_eq!(stored.items["Cool"].exposure, -1.5);
        main.named.book = Some(stored.clone());
        main.named_action(Action::Edit("Warm".into())).unwrap();
        main.recipe.exposure = 0.75;
        let mut external = stored.clone();
        external.items.get_mut("Warm").unwrap().exposure = 2.;
        external
            .commit(&stored, &path, main.stamp, main.photo_id)
            .unwrap();
        main.finish_branch(true);
        assert!(main.named.recovery.is_some());
        assert!(main.named.saved_for_quick.is_none());
        assert_eq!(main.named.editing_name(), Some("Warm"));
        main.named.save_as = Some("Cool".into());
        main.finish_branch(true);
        assert!(main.named.branch.is_some());
        main.named.save_as = Some("Recovered".into());
        main.finish_branch(true);
        assert!(main.named.branch.is_none() && main.named.recovery.is_none());
        let final_book =
            Book::snapshot(&desk::db().unwrap(), &Book::key(&path, main.stamp), false).unwrap();
        assert_eq!(final_book.items["Warm"].exposure, 2.);
        assert_eq!(final_book.items["Cool"].exposure, -1.5);
        assert_eq!(final_book.items["Recovered"].exposure, 0.75);
        assert_ne!(final_book.ids["Warm"], final_book.ids["Recovered"]);
        nav.collect_saved_settings(&mut main);
        nav.check_previous(&path, "Recovered", 0.75);
        main.named_action(Action::Edit("Warm".into())).unwrap();
        main.recipe.exposure = -2.;
        main.finish_branch(false);
        nav.collect_saved_settings(&mut main);
        nav.check_previous(&path, "Recovered", 0.75);
        main.initial = main.recipe.clone();
        main.initial_display = main.recipe.clone();
        main.saved = true;
        nav.collect_saved_settings(&mut main);
        nav.check_previous(&path, "Recovered", 0.75);
        assert!(main.recipe == master);
        assert!(saved_recipe(&path).unwrap() == Recipe::default());
        assert!(std::fs::read(&path).unwrap() == sample);
    }
}
