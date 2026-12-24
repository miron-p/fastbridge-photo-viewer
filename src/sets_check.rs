//! Opt-in native regression using a disposable profile and fixture folder.
use crate::*;

impl Browser {
    pub(crate) fn sets_smoke(&mut self, ctx: &egui::Context) -> bool {
        if self.review_frames >= 2 {
            return true;
        }
        if self.review_frames == 0 {
            let home = std::path::PathBuf::from(
                std::env::var_os("GRAINSTRIDE_DATA_HOME").expect("isolated profile required"),
            );
            assert_eq!(
                std::fs::read_to_string(home.join("fastbridge-sets-smoke.marker")).unwrap(),
                "disposable sets smoke profile\n"
            );
            let home = home.canonicalize().unwrap();
            let catalog = crate::catalog::location().unwrap();
            assert!(
                catalog
                    .parent()
                    .unwrap()
                    .canonicalize()
                    .unwrap()
                    .starts_with(&home)
            );
            assert!(
                self.working_set.paths().is_empty(),
                "profile must have a fresh Working Set"
            );
            assert!(
                crate::collections::load().unwrap().items.is_empty(),
                "profile must have no collections"
            );
            assert!(self.nav.scan.is_none() && self.paths.len() >= 3);
            let original = self.paths.clone();
            self.select(1);
            let selected = self.paths[1].clone();
            // Feed the same event that a physical W produces into the existing handler.
            ctx.input_mut(|i| {
                i.events.push(egui::Event::Key {
                    key: egui::Key::W,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                })
            });
            assert!(self.handle_working_key(ctx));
            assert!(
                self.working_set.contains(&selected),
                "W did not add selection"
            );
            ctx.input_mut(|i| i.events.clear());
            ctx.input_mut(|i| {
                i.events.push(egui::Event::Key {
                    key: egui::Key::W,
                    physical_key: None,
                    pressed: true,
                    repeat: true,
                    modifiers: egui::Modifiers::NONE,
                })
            });
            assert!(!self.handle_working_key(ctx));
            assert!(
                self.working_set.contains(&selected),
                "repeat changed membership"
            );
            ctx.input_mut(|i| i.events.clear());
            ctx.input_mut(|i| {
                i.events.push(egui::Event::Key {
                    key: egui::Key::W,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::CTRL,
                })
            });
            assert!(!self.handle_working_key(ctx));
            assert!(
                self.working_set.contains(&selected),
                "Ctrl+W changed membership"
            );
            ctx.input_mut(|i| i.events.clear());
            ctx.input_mut(|i| {
                i.events.push(egui::Event::Key {
                    key: egui::Key::W,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                })
            });
            assert!(self.handle_working_key(ctx));
            assert!(
                !self.working_set.contains(&selected),
                "second W did not remove selection"
            );
            ctx.input_mut(|i| i.events.clear());
            self.desk.multi = [original[0].clone(), original[2].clone()]
                .into_iter()
                .collect();
            assert_eq!(
                self.working_selection(),
                vec![original[0].clone(), original[2].clone()]
            );
            for added in [true, false] {
                ctx.input_mut(|i| {
                    i.events.push(egui::Event::Key {
                        key: egui::Key::W,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    })
                });
                assert!(self.handle_working_key(ctx));
                ctx.input_mut(|i| i.events.clear());
                assert_eq!(self.working_set.contains(&original[0]), added);
                assert_eq!(self.working_set.contains(&original[2]), added);
            }
            assert!(!self.working_set.contains(&original[0]));
            assert!(!self.working_set.contains(&original[2]));
            self.fullscreen = true;
            assert_eq!(self.working_selection(), vec![selected.clone()]);
            for added in [true, false] {
                ctx.input_mut(|i| {
                    i.events.push(egui::Event::Key {
                        key: egui::Key::W,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    })
                });
                assert!(self.handle_working_key(ctx));
                ctx.input_mut(|i| i.events.clear());
                assert_eq!(self.working_set.contains(&selected), added);
            }
            assert!(!self.working_set.contains(&selected));
            self.fullscreen = false;
            self.desk.multi.clear();
            self.add_to_working_set(&[original[0].clone()]);
            self.desk.multi = [original[0].clone(), original[2].clone()].into_iter().collect();
            ctx.input_mut(|i| i.events.push(egui::Event::Key { key: egui::Key::W, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }));
            assert!(self.handle_working_key(ctx));
            ctx.input_mut(|i| i.events.clear());
            assert!(self.working_set.contains(&original[0]) && self.working_set.contains(&original[2]));
            assert!(self.working_set.undo());
            assert!(self.working_set.contains(&original[0]) && !self.working_set.contains(&original[2]));
            assert!(self.working_set.undo());
            assert!(self.working_set.paths().is_empty());
            self.desk.multi.clear();
            // Copies live exclusively inside the marker-guarded profile; never
            // create sidecars or modify the input fixture (which may be hardlinked).
            let a = home.join("fixture-a");
            let b = home.join("fixture-b");
            std::fs::create_dir(&a).unwrap();
            std::fs::create_dir(&b).unwrap();
            let first = a.join(original[2].file_name().unwrap());
            let second = b.join(selected.file_name().unwrap());
            std::fs::copy(&original[2], &first).unwrap();
            std::fs::copy(&selected, &second).unwrap();
            let members = vec![first, second];
            self.add_to_working_set(&members);
            let set = self.working_set.paths().to_vec();
            let mut library = crate::collections::Library::default();
            library.create("Smoke collection", &set).unwrap();
            library.save().unwrap();
            let loaded = crate::collections::load().unwrap();
            assert_eq!(loaded.items["Smoke collection"], set);
            self.switch_path_source(crate::working_set::PathSource::WorkingSet, set.clone());
            assert_eq!(self.paths, set);
            self.open_path_source("Collection: Smoke collection".into(), set.clone());
            assert_eq!(self.paths, set);
            ctx.data_mut(|d| {
                d.insert_temp(egui::Id::new("sets-smoke-data"), (original, selected, set))
            });
            self.review_frames = 1;
            return false;
        }
        if !self.org.editable() {
            return false;
        }
        let (original, selected, set): (Vec<PathBuf>, PathBuf, Vec<PathBuf>) = ctx
            .data(|d| d.get_temp(egui::Id::new("sets-smoke-data")))
            .unwrap();
        self.select(0);
        let source_selected = self.paths[0].clone();
        let search_result = self.paths[1].clone();
        assert!(self.org.editable(), "isolated catalog is not ready");
        let mut mark = crate::catalog::Mark::default();
        mark.keywords.push("smoke-filter".into());
        self.org.save(&search_result, Some(mark), true);
        self.org.filter.keyword = "smoke-filter".into();
        self.org.search_origin = Some(source_selected.clone());
        self.org.filter.text = search_result
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        self.org.dirty = true;
        self.update_catalog(ctx);
        assert_eq!(self.paths, vec![search_result]);
        self.org.filter.text.clear();
        self.org.filter.keyword.clear();
        self.org.dirty = true;
        self.update_catalog(ctx);
        assert_eq!(self.paths, set);
        assert_eq!(self.paths[self.selected], source_selected);
        self.restore_folder_source();
        assert_eq!(self.paths, original);
        assert_eq!(self.paths[self.selected], selected);
        println!("SETS_SMOKE_OK W=1 collection_save_load=1 search_return=1 folder_selection=1");
        // The enclosing smoke loop can revisit this callback while a source
        // switch finishes decoding. Never replay the completed assertions.
        self.review_frames = 2;
        if let Ok(mode) = std::env::var("GRAINSTRIDE_SETS_CAPTURE") {
            self.dock.show(crate::dock::Panel::Collections);
            self.working_strip = true;
            if mode == "filtered" {
                self.open_path_source("Collection: Smoke collection".into(), set.clone());
                self.org.search_origin = self.paths.first().cloned();
                self.org.filter.text = self.paths[1]
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned();
                self.org.dirty = true;
                self.update_catalog(ctx);
            }
            return false;
        }
        true
    }
}
