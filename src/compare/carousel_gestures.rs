//! A touch screen sends both contact events and an emulated primary pointer.
//! Feed both streams through the real review UI to detect duplicate actions.
use super::*;
use TouchPhase::{Cancel, End, Move, Start};
use egui::{Event, PointerButton, TouchDeviceId, TouchId, TouchPhase};

const SCREENS: [Vec2; 2] = [vec2(910., 512.), vec2(1920., 1080.)];

struct Review {
    ctx: egui::Context,
    screen: Rect,
    store: speed::Store,
    survey: Survey,
}

impl Review {
    fn new(size: Vec2, carousel: bool) -> Self {
        let mut survey = Survey::default();
        survey.carousel = carousel;
        let count = if carousel { 5 } else { 18 };
        survey.list.included = (0..count).collect();
        survey.paths = (0..count)
            .map(|i| PathBuf::from(format!("touch-{i}.jpg")))
            .collect();
        if !carousel {
            survey.list.pin = Some(0);
            survey.list.cursor = 1;
        }
        let mut review = Self {
            ctx: Default::default(),
            screen: Rect::from_min_size(Pos2::ZERO, size),
            store: speed::Store::new(),
            survey,
        };
        review.frame(&[]);
        review
    }

    fn center(&self, index: usize) -> Pos2 {
        self.ctx.data(|d| {
            d.get_temp::<Rect>(egui::Id::new(("test-review-photo", index)))
                .unwrap()
                .center()
        })
    }

    fn frame(&mut self, contacts: &[(u64, TouchPhase, Pos2)]) {
        let mut events = Vec::new();
        for &(id, phase, pos) in contacts {
            events.push(Event::Touch {
                device_id: TouchDeviceId(1),
                id: TouchId(id),
                phase,
                pos,
                force: None,
            });
            if id == 1 {
                events.push(Event::PointerMoved(pos));
                if phase != Move {
                    events.push(Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed: phase == Start,
                        modifiers: Default::default(),
                    });
                    if phase != Start {
                        events.push(Event::PointerGone);
                    }
                }
            }
        }
        // Refill previews evicted by a previous frame when changing pages.
        for i in 0..self.survey.paths.len() {
            self.survey.images.entry(i).or_insert_with(|| {
                let img = egui::ColorImage::from_rgb([60, 40], &[100; 7200]);
                Ok((
                    colour::Preview::new(&self.ctx, "touch test", img),
                    PathBuf::from("touch.jpg"),
                ))
            });
        }
        let _ = self.ctx.run(
            egui::RawInput {
                screen_rect: Some(self.screen),
                events,
                ..Default::default()
            },
            |ctx| {
                assert_eq!(
                    review_frame(
                        &mut self.survey,
                        ctx,
                        &self.store,
                        true,
                        0,
                        &crate::working_set::WorkingSet::default()
                    ),
                    (false, false, None)
                );
            },
        );
    }

    fn swipe(&mut self, delta: Vec2, finish: TouchPhase) {
        let from = self.center(self.survey.list.current());
        self.frame(&[(1, Start, from)]);
        self.frame(&[(1, Move, from + delta)]);
        self.frame(&[(1, finish, from + delta)]);
        self.frame(&[]);
    }
}

#[test]
fn carousel_touch_swipes_act_once_and_cancel_safely() {
    for size in SCREENS {
        for delta in [vec2(-96., 0.), vec2(0., 92.)] {
            let mut review = Review::new(size, true);
            review.swipe(delta, Cancel);
            assert_eq!(review.survey.list.current(), 0);
            assert_eq!(review.survey.list.included, [0, 1, 2, 3, 4]);
            assert!(!review.survey.lenses.active(0));
            review.swipe(delta, End);
            let list = &review.survey.list;
            assert_eq!(list.current(), 1);
            if delta.y > 0. {
                assert_eq!(list.included, [1, 2, 3, 4]);
                assert_eq!(list.removed, [(0, 0)]);
            } else {
                assert_eq!(list.included, [0, 1, 2, 3, 4]);
                assert!(list.removed.is_empty());
            }
        }
    }
}

#[test]
fn flick_uses_lift_position_even_between_frames() {
    for size in SCREENS {
        for carousel in [true, false] {
            for separate_move in [true, false] {
                let mut review = Review::new(size, carousel);
                let from = review.center(review.survey.list.current());
                review.frame(&[(1, Start, from)]);
                if separate_move {
                    review.frame(&[(1, Move, from + vec2(0., 72.))]);
                }
                let end = from - vec2(96., 0.);
                review.frame(&[(1, Move, end), (1, End, end)]);
                review.frame(&[]);
                let list = &review.survey.list;
                assert!(list.removed.is_empty());
                if carousel {
                    assert_eq!(list.current(), 1);
                    assert!(!review.survey.lenses.active(0));
                } else {
                    assert_eq!(list.grid().page, 1);
                    assert_eq!(list.pin, Some(0));
                }
            }
        }
    }
}

#[test]
fn pinned_loupe_receives_last_motion_without_turning_page() {
    for size in SCREENS {
        let mut review = Review::new(size, false);
        let from = review.center(0);
        review.survey.lenses.toggle(0, Vec2::splat(0.5));
        review.frame(&[]);
        review.frame(&[(1, Start, from)]);
        review.frame(&[(1, Move, from - vec2(16., 0.))]);
        let middle = review.survey.lenses.position(0);
        assert!(middle.x < 0.5);
        review.frame(&[(1, End, from - vec2(68., 0.))]);
        review.frame(&[]);
        assert!(review.survey.lenses.position(0).x < middle.x);
        assert_eq!(review.survey.list.grid().page, 0);
        assert_eq!(review.survey.list.pin, Some(0));
        assert_eq!(review.survey.list.current(), 1);
    }
}

#[test]
fn spread_opens_detail_without_turning_even_when_primary_lifts_last() {
    for size in SCREENS {
        for first in [1, 2] {
            let mut review = Review::new(size, true);
            let at = review.center(0);
            let pos = |id: u64, radius: f32| at + vec2(if id == 1 { -radius } else { radius }, 0.);
            review.frame(&[(1, Start, pos(1, 20.))]);
            review.frame(&[(2, Start, pos(2, 20.))]);
            for radius in [40., 80.] {
                review.frame(&[(1, Move, pos(1, radius)), (2, Move, pos(2, radius))]);
            }
            assert!(review.survey.lenses.active(0));
            for finger in [first, 3 - first] {
                review.frame(&[(finger, End, pos(finger, 80.))]);
                assert_eq!(review.survey.list.current(), 0);
            }
            review.frame(&[]);
            assert!(review.survey.lenses.active(0));
            assert_eq!(review.survey.list.included, [0, 1, 2, 3, 4]);
        }
    }
}

#[test]
fn survey_swipes_one_page_without_losing_the_reference() {
    for size in SCREENS {
        let mut review = Review::new(size, false);
        for (dx, page) in [(-96., 1), (96., 0)] {
            review.swipe(vec2(dx, 0.), End);
            let list = &review.survey.list;
            assert_eq!(list.grid().page, page);
            assert_eq!(list.pin, Some(0));
            assert!(review.survey.images.contains_key(&0));
            assert_eq!(list.included.len(), 18);
        }
    }
}

#[test]
fn retry_reloads_only_the_reconnected_photo() {
    let mut review = Review::new(SCREENS[0], false);
    let list = review.survey.list.included.clone();
    let dir = std::env::temp_dir().join(format!("review-retry-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("reconnected.png");
    review.survey.paths[1] = path.clone();
    review
        .survey
        .images
        .insert(1, Err("Disconnected drive".into()));
    review.frame(&[]);
    let rect = review.ctx.data(|d| {
        d.get_temp::<Rect>(egui::Id::new(("test-review-card", 1usize)))
            .unwrap()
    });
    // Caption reserves 24 points below the photo. The Retry button sits
    // just below the image midline.
    let at = rect.center() - vec2(0., 1.);
    review.frame(&[(1, Start, at)]);
    review.frame(&[(1, End, at)]);
    assert!(!review.survey.images.contains_key(&1));
    assert_eq!(review.survey.images.len(), 8);
    assert_eq!(review.survey.list.pin, Some(0));
    assert_eq!(review.survey.list.included, list);
    let visible: Vec<_> = (0..9).collect();
    let reload = |s: &mut Survey| {
        let start = std::time::Instant::now();
        loop {
            s.load(&review.ctx, &visible, &review.store);
            if s.job.is_none() {
                break;
            }
            assert!(start.elapsed().as_secs() < 10);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    reload(&mut review.survey);
    assert!(review.survey.images[&1].is_err());
    image::RgbImage::new(120, 80).save(&path).unwrap();
    let _ = review.ctx.run(
        egui::RawInput {
            screen_rect: Some(review.screen),
            events: vec![Event::Key {
                key: egui::Key::R,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Default::default(),
            }],
            ..Default::default()
        },
        |ctx| {
            review_frame(
                &mut review.survey,
                ctx,
                &review.store,
                true,
                0,
                &crate::working_set::WorkingSet::default(),
            );
        },
    );
    reload(&mut review.survey);
    assert!(review.survey.images[&1].is_ok());
    assert_eq!(review.survey.images.len(), 9);
    assert_eq!(review.survey.list.included, list);
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn retry_detail_preserves_pinned_reference_and_selection() {
    let dir = std::env::temp_dir().join(format!("detail-retry-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let reference = dir.join("reference.png");
    let photo = dir.join("offline.png");
    image::RgbImage::new(240, 160).save(&reference).unwrap();
    let mut review = Review::new(SCREENS[0], false);
    let list = review.survey.list.included.clone();
    for (i, path) in [reference.clone(), photo.clone()].into_iter().enumerate() {
        review.survey.paths[i] = path.clone();
        review
            .survey
            .images
            .get_mut(&i)
            .unwrap()
            .as_mut()
            .unwrap()
            .1 = path;
        review.survey.lenses.toggle(i, Vec2::splat(0.5));
    }
    review.survey.lenses.zoom = 1;
    let wait = |r: &mut Review, ready: usize, failed: bool| {
        let start = std::time::Instant::now();
        loop {
            r.frame(&[]);
            if r.survey.lenses.ready_count() == ready && r.survey.lenses.failed(1) == failed {
                break;
            }
            assert!(start.elapsed().as_secs() < 8, "detail did not settle");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    wait(&mut review, 1, true);
    let at = review.center(1);
    review.frame(&[(1, Start, at)]);
    review.frame(&[(1, End, at)]);
    assert!(!review.survey.lenses.failed(1));
    assert!(review.survey.lenses.active(1));
    wait(&mut review, 1, true);
    image::RgbImage::new(240, 160).save(&photo).unwrap();
    let _ = review.ctx.run(
        egui::RawInput {
            screen_rect: Some(review.screen),
            events: vec![Event::Key {
                key: egui::Key::R,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Default::default(),
            }],
            ..Default::default()
        },
        |ctx| {
            review_frame(
                &mut review.survey,
                ctx,
                &review.store,
                true,
                0,
                &crate::working_set::WorkingSet::default(),
            );
        },
    );
    wait(&mut review, 2, false);
    assert_eq!(review.survey.list.pin, Some(0));
    assert_eq!(review.survey.list.included, list);
    assert_eq!(review.survey.list.current(), 1);
    assert_eq!(review.survey.lenses.zoom, 1);
    review.frame(&[(1, Start, at)]);
    review.frame(&[(1, End, at)]);
    assert!(!review.survey.lenses.active(1));
    assert!(review.survey.lenses.active(0));
    std::fs::remove_file(photo).unwrap();
    std::fs::remove_file(reference).unwrap();
    std::fs::remove_dir(dir).unwrap();
}
