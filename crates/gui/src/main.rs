//! Desktop interface. It only calls the core and changes nothing.

mod i18n;
#[cfg(test)]
mod render_test;
mod ui;
mod worker;

use eframe::egui;

struct App {
    texts: i18n::Texts,
    state: ui::State,
    tab: ui::Tab,
    worker: worker::Worker,
}

impl eframe::App for App {
    fn logic(&mut self, _ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Ok(update) = self.worker.updates.try_recv() {
            match update {
                Ok(data) => {
                    self.state.data = Some(data);
                    self.state.error = None;
                }
                Err(code) => self.state.error = Some(code),
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if ui::draw(ui, &self.texts, &self.state, &mut self.tab) {
            self.worker.refresh();
        }
    }
}

fn main() -> eframe::Result {
    let texts = i18n::Texts::new(i18n::Language::detect());
    let title = texts.get("app.title");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id("sync-everything")
            .with_inner_size([960.0, 720.0])
            .with_min_inner_size([480.0, 360.0]),
        ..Default::default()
    };
    eframe::run_native(
        &title,
        options,
        Box::new(|cc| {
            ui::setup_style(&cc.egui_ctx);
            let ctx = cc.egui_ctx.clone();
            Ok(Box::new(App {
                texts,
                state: ui::State::default(),
                tab: ui::Tab::default(),
                worker: worker::Worker::start(move || ctx.request_repaint()),
            }))
        }),
    )
}
