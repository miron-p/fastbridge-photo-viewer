use super::*;
#[derive(Default)]
pub struct Maintenance {
    pub enabled: bool,
    pub excluded: HashSet<PathBuf>,
    job: Option<(speed::Cancel, mpsc::Receiver<String>)>,
}
impl Browser {
    pub(crate) fn apply_folder_cache(&mut self) {
        self.store.enabled = self.desk.maintenance.enabled;
        if let Some(cache) = &self.store.disk {
            cache.set_policy(self.store.enabled, &self.desk.maintenance.excluded);
        }
    }
    pub(super) fn poll_cache(&mut self) {
        if let Some((_, rx)) = &self.desk.maintenance.job {
            loop {
                match rx.try_recv() {
                    Ok(msg) => self.desk.message = msg,
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.desk.maintenance.job = None;
                        break;
                    }
                }
            }
        }
    }
    pub(crate) fn cache_menu(&mut self, ui: &mut Ui) {
        let Some(cache) = self.store.disk.clone() else {
            ui.weak("Disk cache unavailable");
            return;
        };
        let dir = self.nav.folder.clone();
        let mut disabled = self.desk.maintenance.excluded.contains(&dir);
        if ui
            .checkbox(&mut disabled, "Bypass disk cache for this folder")
            .changed()
        {
            let set = &mut self.desk.maintenance.excluded;
            if disabled {
                set.insert(dir);
            } else {
                set.remove(&dir);
            }
            if let Err(e) = db().and_then(|c| put(&c, "cache_excluded", set)) {
                self.desk.message = e;
            }
            self.apply_folder_cache();
        }
        if let Some((cancel, _)) = &self.desk.maintenance.job {
            ui.label(&self.desk.message);
            if ui.button("Stop cache job").clicked() {
                speed::stop(cancel);
            }
            return;
        }
        for selection in [false, true] {
            ui.separator();
            ui.strong(if selection {
                "Selection"
            } else {
                "Entire scanned folder"
            });
            for action in ["Build", "Verify", "Purge"] {
                if !ui
                    .add_enabled(
                        action != "Build" || self.store.enabled,
                        egui::Button::new(action),
                    )
                    .clicked()
                {
                    continue;
                }
                let paths = if selection {
                    self.selection()
                } else {
                    self.org.all.as_ref().unwrap_or(&self.paths).clone()
                };
                if action == "Purge" {
                    self.ahead.cancel();
                    self.store.clear(false);
                    self.nav.tiles.clear();
                }
                let edits = self.store.edits.clone();
                let (tx, rx) = mpsc::channel();
                let cancel = speed::Cancel::default();
                self.desk.maintenance.job = Some((cancel.clone(), rx));
                let ctx = ui.ctx().clone();
                std::thread::spawn(move || {
                    speed::background_io();
                    let mut failures = 0;
                    let mut done = 0usize;
                    let mut skipped = 0;
                    for path in &paths {
                        if speed::cancelled(&cancel) {
                            break;
                        }
                        if let Some(key) = disk::Cache::key(path) {
                            if action != "Purge" && !cache.allows(&key) {
                                skipped += 1;
                                done += 1;
                                continue;
                            }
                            let recipe = edits.get(path);
                            for (edge, tile) in [(1024, false), (2560, false), (2560, true)] {
                                let k = key.clone().at(edge).edited(recipe.as_ref());
                                if action == "Purge" {
                                    if cache.remove_current(&k, tile).is_err() {
                                        failures += 1;
                                    }
                                    continue;
                                }
                                if cache.read(&k, tile).is_some() {
                                    continue;
                                }
                                if action == "Verify" {
                                    failures += 1;
                                    continue;
                                }
                                let result = if let Some(r) = recipe.clone() {
                                    develop::edited_photo(path, r, edge, false, &cancel)
                                } else {
                                    crate::render_at(path, false, false, &cancel, edge)
                                };
                                if let Ok(p) = result {
                                    if tile {
                                        let img = image::DynamicImage::ImageRgba8((*p.img).clone())
                                            .thumbnail(224, 168)
                                            .into_rgba8();
                                        cache.write(&k, true, &img, "", "");
                                    } else {
                                        cache.write(
                                            &k,
                                            false,
                                            &p.img,
                                            &p.metadata,
                                            &format!("PREVIEW|{}", p.dims),
                                        );
                                    }
                                    if cache.read(&k, tile).is_none() {
                                        failures += 1;
                                    }
                                } else {
                                    failures += 1;
                                }
                            }
                        } else {
                            failures += 1;
                        }
                        done += 1;
                        if done.is_multiple_of(10) {
                            let _ = tx.send(format!("Cache {action} · {done} / {}", paths.len()));
                            ctx.request_repaint();
                        }
                    }
                    let _=tx.send(format!("Cache {action} · {done} / {} photos · {skipped} bypassed · {failures} missing or failed entries",paths.len()));
                    ctx.request_repaint();
                });
                ui.close_menu();
                return;
            }
        }
    }
}
