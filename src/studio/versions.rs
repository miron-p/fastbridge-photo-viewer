//! Open a separate named copy without navigating either filmstrip.
use super::*;

impl Session {
    pub(crate) fn working_reserved(&self, path: &Path) -> bool {
        // The working edit can reopen beside a pinned version of the same
        // source. Other aliases and batch operations keep the normal guard.
        if self
            .child
            .as_ref()
            .is_some_and(|e| e.named.separate && e.file == path)
        {
            return false;
        }
        self.reserved(path)
    }
}

impl Browser {
    pub(super) fn open_requested_copy(&mut self, ctx: &egui::Context) {
        let Some(main) = self.editor.as_mut() else {
            return;
        };
        let peer = self
            .studio
            .child
            .as_ref()
            .filter(|e| e.named.separate && e.file == main.file)
            .and_then(|e| e.named.editing_name());
        main.named.set_peer(peer);
        let Some(label) = main.named.window_request.take() else {
            return;
        };
        if self.studio.child.is_some() {
            if peer != Some(&label) {
                main.status = "Finish the open second window before comparing another copy.".into();
            }
            ctx.send_viewport_cmd_to(viewport(), egui::ViewportCommand::Focus);
            return;
        }
        let rs = self
            .engine
            .as_ref()
            .filter(|_| !self.cpu && self.desk.camera.gpu)
            .map(|g| (g.rs.clone(), g.sensor.clone()));
        match main.open_copy_window(&label, ctx.clone(), rs, &self.desk.camera) {
            Ok(child) => {
                main.named.set_peer(Some(&label));
                self.studio.follow = false;
                self.studio.tracking = FollowState::default();
                self.studio.child_multi.clear();
                self.studio.views.detach();
                self.studio.refresh_profile = true;
                self.studio.child = Some(Box::new(child));
            }
            Err(e) => main.status = e,
        }
        ctx.request_repaint();
    }
}

impl Session {
    pub(crate) fn copy_window_smoke(
        &mut self,
        ctx: &egui::Context,
        main: &mut develop::Editor,
        step: &mut u32,
        inspect: bool,
    ) -> bool {
        match *step {
            0 => {
                if !main.settled_for_test() {
                    return false;
                }
                main.start_window_smoke();
            }
            1 | 2 => {
                let child = self
                    .child
                    .as_mut()
                    .expect("Second version window failed to open");
                assert_eq!(child.named.editing_name(), Some("Dark"));
                assert_eq!(main.named.editing_name(), Some("Light"));
                if !main.settled_for_test() || !child.settled_for_test() {
                    return false;
                }
                assert!(Arc::ptr_eq(
                    main.original.as_ref().unwrap(),
                    child.original.as_ref().unwrap()
                ));
                if *step == 1 {
                    if let Ok(count) = std::env::var("GRAINSTRIDE_DUAL_GPU") {
                        assert!(main.gpu && child.gpu, "Both editors need GPU previews");
                        let key = egui::Id::new("dual-gpu-test");
                        let (round, since) = ctx.data(|d| {
                            d.get_temp::<(u32, std::time::Instant)>(key)
                                .unwrap_or_else(|| (0, std::time::Instant::now()))
                        });
                        if round != 0 {
                            bench::sample("dual-gpu", since.elapsed().as_secs_f64() * 1000.);
                        }
                        if round < count.parse::<u32>().unwrap().clamp(1, 256) {
                            let delta = if round % 2 == 0 { 0.6 } else { -0.3 };
                            main.recipe.exposure = delta;
                            child.recipe.exposure = -delta;
                            ctx.data_mut(|d| {
                                d.insert_temp(key, (round + 1, std::time::Instant::now()))
                            });
                            return false;
                        }
                    }
                    if inspect {
                        self.linked_zoom = true;
                        main.state.native_focus_smoke();
                        child.state.link_view(&main.state);
                    }
                    main.recipe.exposure = 0.75;
                    child.recipe.exposure = -1.;
                    // Give both editors a frame to submit their next render.
                    bench::sample("two-versions", 0.);
                } else {
                    if inspect {
                        for editor in [&*main, &**child] {
                            let Some((area, texture)) = &editor.detail else {
                                return false;
                            };
                            if Some(*area) != editor.region {
                                return false;
                            }
                            let [x, y, w, h] = *area;
                            let [width, height] = editor.dimensions;
                            assert_eq!(texture.size(), [w as usize, h as usize]);
                            // Two windows of different sizes should resolve the same
                            // off-centre photo point, to within one sensor pixel.
                            assert!((x as f32 + 0.5 * w as f32 - 0.4 * width as f32).abs() <= 1.);
                            assert!((y as f32 + 0.5 * h as f32 - 0.6 * height as f32).abs() <= 1.);
                            println!("LINKED_DETAIL,{x},{y},{w},{h},{width},{height}");
                        }
                        self.linked_zoom = false;
                    }
                    bench::sample("versions-adjusted", 0.);
                    child.roll.done = true;
                }
            }
            3 => {
                assert!(self.child.is_none(), "Second version failed to close");
                assert_eq!(main.recipe.exposure, 0.75);
                main.roll.done = true;
            }
            4 => {
                assert!(main.named.branch.is_none() && !main.saved);
                let book = develop::versions::delivery_versions(&main.file).unwrap();
                assert_eq!(book["Light"].exposure, 0.75);
                assert_eq!(book["Dark"].exposure, -1.);
                assert!(develop::saved_recipe(&main.file).unwrap() == develop::Recipe::default());
                bench::sample("versions-closed", 0.);
                return true;
            }
            _ => return true,
        }
        *step += 1;
        false
    }
}
