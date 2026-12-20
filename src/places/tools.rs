use super::*;
impl Dialog {
    fn save_spots(&mut self, spots: Vec<Spot>) {
        match desk::db().and_then(|db| desk::put(&db, "named_places_v1", &spots)) {
            Ok(()) => {
                self.strip_private = false;
                self.spots = spots;
                self.status = "Places updated".into()
            }
            Err(e) => self.status = e,
        }
    }
    pub(super) fn tools(&mut self, ui: &mut egui::Ui) {
        ui.collapsing("Saved places, radius and privacy",|ui|{
            let pin=parse(&self.latitude,&self.longitude);
            ui.horizontal_wrapped(|ui|{
                ui.add(egui::TextEdit::singleline(&mut self.name).hint_text("Place name").desired_width(140.));
                ui.add(egui::DragValue::new(&mut self.km).range(0.01..=20000.).suffix(" km"));
                ui.checkbox(&mut self.private,"Privacy zone");
                if ui.add_enabled(!self.name.trim().is_empty()&&pin.is_some(),egui::Button::new("Save place")).clicked()&&let Some(pos)=pin{
                    let mut spots=self.spots.clone();
                    spots.push(Spot{name:self.name.clone(),pos,km:self.km,private:self.private});
                    self.save_spots(spots);
                }
                if ui.button("Select near pin").clicked()&&let Some(p)=pin{
                    let km=self.km;
                    self.select(|r|r.point.is_some_and(|q|distance(q,p)<=km))
                }
            });
            for (i,s) in self.spots.clone().iter().enumerate(){
                let mut remove=false;
                ui.horizontal_wrapped(|ui|{
                    ui.strong(&s.name);
                    ui.label(format!("{:.2} km",s.km));
                    if s.private{ui.label("Private");}
                    else if ui.button("Center").clicked(){self.set(s.pos);self.map.center(s.pos.0,s.pos.1)}
                    if ui.button("Select inside").clicked(){self.select(|r|r.point.is_some_and(|p|distance(p,s.pos)<=s.km))}
                    remove=ui.button("Forget").clicked();
                });
                if remove{
                    let mut spots=self.spots.clone();
                    spots.remove(i);
                    self.save_spots(spots);
                    break;
                }
            }
            ui.small("Local place names and coordinates are stored in the unencrypted catalog. Choose a tab-separated Name / Latitude / Longitude file or unpacked GeoNames text for offline lookup.");
            if ui.add_enabled(pin.is_some(),egui::Button::new("Find nearest place in file…")).clicked()&&let Some(p)=pin&&let Some(path)=rfd::FileDialog::new().pick_file(){
                self.run(move||data::nearest(&path,p).map(Finished::Note));
            }
        });
        ui.collapsing("Match a GPX track", |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.button("Choose GPX…").clicked()
                    && let Some(path) = rfd::FileDialog::new()
                        .add_filter("Track", &["gpx"])
                        .pick_file()
                {
                    self.run(move || data::read_track(&path).map(Finished::Track));
                }
                ui.label(format!("{} timed points", self.track.count()));
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("Camera UTC offset, if missing");
                ui.add(
                    egui::DragValue::new(&mut self.offset)
                        .range(-720..=840)
                        .suffix(" min"),
                );
                ui.label("Clock correction");
                ui.add(
                    egui::DragValue::new(&mut self.delta)
                        .range(-86400..=86400)
                        .suffix(" s"),
                );
                ui.label("Maximum gap");
                ui.add(
                    egui::DragValue::new(&mut self.gap)
                        .range(1..=86400)
                        .suffix(" s"),
                );
            });
            if ui
                .add_enabled(
                    self.track.count() > 0,
                    egui::Button::new("Match checked photos to track"),
                )
                .clicked()
            {
                self.match_track();
            }
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn private_radius_crosses_antimeridian() {
        let spots = [Spot {
            name: "Test".into(),
            pos: (0., 179.999),
            private: true,
            km: 1.,
        }];
        assert!(private((0., -179.999), &spots));
        assert!(!private((0., -179.), &spots));
        assert_eq!(parse("NaN", "0"), None);
    }
}
