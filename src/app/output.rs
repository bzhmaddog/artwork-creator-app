//! Export and print: the output scene, background jobs, previews and the Export
//! and Print windows and panel.

use super::*;
use crate::ui::tokens::{BLOCK_GAP, DIALOG_MARGIN};

/// The Export or Print window, titled `title`: neither collapsed nor resized, put in the
/// middle of the app's window each time it opens (`opened`, then cleared), and movable
/// from there.
fn output_window<'a>(
    ctx: &egui::Context,
    title: &'a str,
    id: &str,
    opened: &mut bool,
) -> egui::Window<'a> {
    let middle = ctx.content_rect().center();
    let id = egui::Id::unique(id);
    // Where it was left last time, put back in the middle. Not with `current_pos`, which
    // a window moved by its title bar undoes.
    if std::mem::take(opened)
        && let Some(mut state) = egui::AreaState::load(ctx, id)
    {
        state.pivot_pos = Some(middle);
        state.pivot = egui::Align2::CENTER_CENTER;
        let layer = egui::LayerId::new(egui::Order::Middle, id);
        ctx.memory_mut(|m| m.areas_mut().set_state(layer, state));
    }
    egui::Window::new(title)
        .id(id)
        .collapsible(false)
        .resizable(false)
        // Placed by its middle: egui keeps that point where the window was put or moved.
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(middle)
}

/// The Export and Print windows' [`dialog_buttons`], at the bottom of the window: level
/// with the preview's `bottom` edge beside them, or lower under settings taller than it.
fn output_buttons(ui: &mut egui::Ui, bottom: f32, ok: &str, can: bool) -> (bool, bool) {
    let row = crate::ui::tokens::BUTTONS_GAP + ui.spacing().interact_size.y;
    ui.add_space((bottom - row - ui.cursor().top()).max(0.0));
    dialog_buttons(ui, ok, can)
}

impl ArtworkApp {
    /// What the export cuts, with its bleed: the print settings'.
    pub(super) fn cuts(&self) -> render::Cuts {
        self.export_settings.cuts()
    }

    /// What gets exported or printed, with text and shapes drawn for `dpi`.
    pub(super) fn output_scene(&self, dpi: f32) -> Scene {
        let s = &self.export_settings;
        self.scene(dpi, s.print_lines)
            .with_marks(s.crop_marks, s.registration_marks)
            .mirrored(s.mirror, s.mirror_vertical)
    }

    /// The page with text and shapes drawn for `dpi`, and the lines of the template's
    /// elements of the kinds `lines` says.
    pub(super) fn scene(&self, dpi: f32, lines: [bool; template::KINDS]) -> Scene {
        let colors: Vec<[u8; 3]> = self
            .canvas
            .element_color
            .iter()
            .map(|c| [c.r(), c.g(), c.b()])
            .collect();
        // Text and shapes are drawn again at the output resolution.
        let mut doc = self.doc.clone();
        text::prepare_export(&mut doc, dpi);
        shape::prepare_export(&mut doc, dpi);
        Scene::new(&doc, self.template.as_ref(), &colors, lines, self.cuts())
    }

    /// Runs `job` on a background thread, with the progress window.
    pub(super) fn start_job(
        &mut self,
        prints: bool,
        job: impl FnOnce(&export::Progress) -> Result<Vec<PathBuf>, String> + Send + 'static,
    ) {
        self.export_open = false;
        self.print_open = false;
        self.job_prints = prints;
        self.export_progress = export::Progress::default();
        self.export_started = Instant::now();
        let progress = self.export_progress.clone();
        self.export_job = Some(std::thread::spawn(move || job(&progress)));
    }

    /// Renders and writes the export on a background thread.
    pub(super) fn start_export(&mut self, base: PathBuf) {
        let scene = self.output_scene(self.export_settings.dpi.clamp(72, 1200) as f32);
        let settings = self.export_settings.clone();
        self.start_job(false, move |progress| {
            export::run(&scene, &settings, &base, progress)
        });
    }

    /// Opens the system print dialog over the app's window, then prints in the
    /// background.
    #[cfg(windows)]
    pub(super) fn choose_printer(&mut self, frame: &eframe::Frame) {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let owner = frame.window_handle().ok().and_then(|h| match h.as_raw() {
            RawWindowHandle::Win32(w) => Some(w.hwnd.get()),
            _ => None,
        });
        let paper = crate::export::printing::Paper::of(&self.doc, &self.export_settings);
        match crate::export::printing::choose(owner, &paper) {
            Ok(Some(printer)) => {
                let scene = self.output_scene(crate::export::printing::MAX_PRINT_DPI);
                let settings = self.export_settings.clone();
                let title = self.project_name();
                self.start_job(true, move |progress| {
                    crate::export::printing::print(
                        printer, &scene, &settings, &title, None, progress,
                    )
                    .map(|()| Vec::new())
                });
            }
            Ok(None) => {}
            Err(e) => self.messages.push(e),
        }
    }

    /// Prints through CUPS in the background.
    #[cfg(not(windows))]
    pub(super) fn start_print(&mut self) {
        let paper = crate::export::printing::Paper::of(&self.doc, &self.export_settings);
        let to = self.print_destination(&paper);
        let scene = self.output_scene(self.export_settings.dpi.clamp(72, 1200) as f32);
        let settings = self.export_settings.clone();
        let title = self.project_name();
        self.start_job(true, move |progress| {
            crate::export::printing::print(&to, &paper, &scene, &settings, &title, progress)
                .map(|()| Vec::new())
        });
    }

    /// Reports a failed or canceled export once its thread has finished.
    pub(super) fn poll_export(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.export_job else { return };
        if !job.is_finished() {
            ctx.request_repaint_after(Duration::from_millis(100));
            return;
        }
        let result = self.export_job.take().map(|j| j.join());
        match result {
            // Success is silent: the progress window closing is enough.
            Some(Ok(Ok(paths))) => {
                log::info!("exported {paths:?}");
                // The guided tour's last task.
                let pdf = |p: &PathBuf| p.extension().is_some_and(|e| e == "pdf");
                self.tour_exported_pdf |= !self.job_prints && paths.iter().any(pdf);
            }
            Some(Ok(Err(e))) if e == render::CANCELED => {
                let title = match self.job_prints {
                    true => tr!("PRINT_CANCELED"),
                    false => tr!("EXPORT_CANCELED"),
                };
                (self.toasts).push(Toast::new("output_canceled", Intent::Info, title, ""));
            }
            Some(Ok(Err(e))) if self.job_prints => self.messages.push(tr!("PRINT_FAILED", e = e)),
            Some(Ok(Err(e))) => self.messages.push(tr!("EXPORT_FAILED", e = e)),
            Some(Err(_)) => self.messages.push(tr!("EXPORT_FAILED_UNEXPECTEDLY").into()),
            None => {}
        }
    }

    /// Re-renders the Export window's preview when the project or the export options
    /// changed. Uses the layers' preview images, so it stays quick.
    pub(super) fn update_export_preview(&mut self, ctx: &egui::Context) {
        let colors: Vec<[u8; 3]> = self
            .canvas
            .element_color
            .iter()
            .map(|c| [c.r(), c.g(), c.b()])
            .collect();
        let s = &self.export_settings;
        let mut h = std::collections::hash_map::DefaultHasher::new();
        serde_json::to_string(&self.doc)
            .unwrap_or_default()
            .hash(&mut h);
        let cuts = self.cuts();
        (&colors, s.print_lines, cuts, &self.template_stamp).hash(&mut h);
        (
            s.crop_marks,
            s.registration_marks,
            s.mirror,
            s.mirror_vertical,
        )
            .hash(&mut h);
        // Images loaded or reloaded change the pixels, not the saved project.
        for leaf in self.doc.leaves() {
            leaf.layer.shown_preview().map(Arc::as_ptr).hash(&mut h);
        }
        let key = h.finish();
        if self.export_preview.as_ref().is_some_and(|(k, _)| *k == key) {
            return;
        }
        let scene = Scene::preview(
            &self.doc,
            self.template.as_ref(),
            &colors,
            s.print_lines,
            cuts,
        )
        .with_marks(s.crop_marks, s.registration_marks);
        let scene = scene.mirrored(s.mirror, s.mirror_vertical);
        let [pw, ph] = self.doc.page_mm();
        // Rendered at twice the shown width, for high-DPI screens.
        let dpi = EXPORT_PREVIEW_WIDTH * 2.0 / (pw.max(ph) / 25.4);
        match render::compose(&scene, dpi, true) {
            Ok(pixmap) => {
                let image = ColorImage::from_rgba_premultiplied(
                    [pixmap.width() as usize, pixmap.height() as usize],
                    pixmap.data(),
                );
                let texture = match self.export_preview.take() {
                    Some((_, mut t)) => {
                        t.set(image, TextureOptions::LINEAR);
                        t
                    }
                    None => ctx.load_texture("export-preview", image, TextureOptions::LINEAR),
                };
                self.export_preview = Some((key, texture));
            }
            Err(e) => log::warn!("export preview: {e}"),
        }
    }

    /// Progress window shown while an export runs, with a Cancel button.
    pub(super) fn export_progress_window(&mut self, ctx: &egui::Context) {
        if self.export_job.is_none() {
            return;
        }
        let (fraction, stage) = self.export_progress.get();
        let canceling = self.export_progress.is_canceled();
        let title = if self.job_prints {
            tr!("PRINT_PROGRESS_TITLE")
        } else {
            tr!("EXPORT_PROGRESS_TITLE")
        };
        let seconds = self.export_started.elapsed().as_secs_f32();
        let progress = (stage.as_str(), fraction);
        dialog(ctx, "export-progress").show(ctx, |ui| {
            if crate::ui::progress::window(ui, title, progress, seconds, canceling) {
                self.export_progress.cancel();
            }
        });
    }

    /// The export preview, with the sheets over it when the page is split; they are
    /// dragged on it to move them. Shared by the Export and Print windows. Returns where
    /// its bottom edge is, for [`output_buttons`].
    pub(super) fn output_preview(&mut self, ui: &mut egui::Ui) -> f32 {
        let Some((tex, size)) = self
            .export_preview
            .as_ref()
            .map(|(_, t)| (t.id(), t.size_vec2()))
        else {
            return ui.cursor().top();
        };
        let page_mm = self.doc.page_mm();
        let tiling = self.export_settings.tiling();
        // A tall page is shown narrower, so that the buttons under it stay on the screen.
        let height = (ui.ctx().content_rect().height() - EXPORT_PREVIEW_CLEARANCE).max(1.0);
        let size = size * (EXPORT_PREVIEW_WIDTH / size.x).min(height / size.y);
        // When tiled, the sheets are dragged around on the preview.
        let sense = if tiling.is_some() {
            egui::Sense::drag()
        } else {
            egui::Sense::hover()
        };
        let framed = egui::Frame::new()
            .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
            .show(ui, |ui| ui.add(egui::Image::new((tex, size)).sense(sense)));
        let bottom = framed.response.rect.bottom();
        let image = framed.inner;
        let shown = image.rect;
        if let Some(t) = tiling {
            let k = shown.width() / page_mm[0];
            let offset = &mut self.export_settings.tile_offset_mm;
            if image.dragged() {
                let d = image.drag_delta() / k;
                *offset = [offset[0] + d.x, offset[1] + d.y];
            }
            image
                .on_hover_cursor(egui::CursorIcon::Grab)
                .on_hover_text(tr!("EXPORT_TILE_DRAG_HINT"));
            // Each sheet's artwork, where the overlaps show as
            // bands between double lines.
            let [cw, ch] = t.content_mm();
            let painter = ui.painter_at(shown);
            for tile in t.tiles(page_mm) {
                let [x, y] = tile.origin_mm;
                let r = egui::Rect::from_min_size(
                    shown.min + egui::vec2(x * k, y * k),
                    egui::vec2(cw * k, ch * k),
                );
                painter.rect_stroke(
                    r,
                    0.0,
                    egui::Stroke::new(crate::ui::tokens::STROKE, TILE_COLOR),
                    egui::StrokeKind::Inside,
                );
            }
        }
        // As far from the settings beside it as from the window's edges.
        ui.add_space(f32::from(DIALOG_MARGIN));
        bottom
    }

    /// Esc closes the Export or Print window, as Cancel does: not when it is for what has
    /// the keyboard (`typing`), an open list or menu, or a dialog over the window. Taken
    /// before the canvas is shown, so that it isn't also the canvas'.
    pub(super) fn cancel_output_on_escape(&mut self, ctx: &egui::Context, typing: bool) {
        if !(self.export_open || self.print_open)
            || typing
            || self.browser.is_open()
            || egui::Popup::is_any_open(ctx)
            || ctx.memory(|m| m.top_modal_layer()).is_some()
        {
            return;
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.export_open = false;
            self.print_open = false;
        }
    }

    /// The formats to export, in the Export window. The rest is in Preferences.
    pub(super) fn export_formats(&mut self, ui: &mut egui::Ui) {
        let s = &mut self.export_settings;
        ui.horizontal(|ui| {
            ui.label(tr!("EXPORT_FORMATS"));
            ui.checkbox(&mut s.png, "PNG");
            ui.checkbox(&mut s.pdf, "PDF");
            ui.checkbox(&mut s.svg, "SVG")
                .on_hover_text(tr!("EXPORT_SVG_HINT"));
        });
        self.marks_warning(ui);
    }

    /// Warns of crop or registration marks falling off the page or the sheets.
    pub(super) fn marks_warning(&self, ui: &mut egui::Ui) {
        let s = &self.export_settings;
        let page_mm = self.doc.page_mm();
        let Some(template) = self.template.as_ref() else {
            return;
        };
        if !template.has(ElementKind::Outline) || !(s.crop_marks || s.registration_marks) {
            return;
        }
        let elements = render::placed_elements(&self.doc, template);
        let marks = render::trim_box(elements.iter()).map(|trim| {
            let mut marks =
                crate::export::marks::marks(trim, s.bleed_mm, s.crop_marks, s.registration_marks);
            // Where they print: the sheets lie over the mirrored page.
            for p in marks.iter_mut().flat_map(|m| &mut m.points) {
                if s.mirror {
                    p[0] = page_mm[0] - p[0];
                }
                if s.mirror_vertical {
                    p[1] = page_mm[1] - p[1];
                }
            }
            marks
        });
        // What gets printed: the page, or when split, the sheets' artwork, which may
        // reach past the page.
        let (lo, hi) = match s.tiling() {
            Some(t) => t.covered(page_mm),
            None => ([0.0, 0.0], page_mm),
        };
        let off = marks
            .as_ref()
            .and_then(crate::export::marks::bounds)
            .is_some_and(|(mn, mx)| {
                mn[0] < lo[0] || mn[1] < lo[1] || mx[0] > hi[0] || mx[1] > hi[1]
            });
        if off {
            ui.add_space(BLOCK_GAP);
            crate::ui::callout::callout(
                ui,
                crate::ui::callout::Tone::Warning,
                if s.tile {
                    tr!("EXPORT_MARKS_OFF_SHEETS")
                } else {
                    tr!("EXPORT_MARKS_OFF_PAGE")
                },
            );
        }
    }

    /// Export options; the Export button opens the save dialog.
    pub(super) fn export_window(&mut self, ctx: &egui::Context) {
        if !self.export_open {
            return;
        }
        let page_mm = self.doc.page_mm();
        let mut open = self.export_open;
        let mut go = false;
        let mut close = false;
        output_window(
            ctx,
            tr!("EXPORT_WINDOW_TITLE"),
            "export_window",
            &mut self.output_opened,
        )
        .open(&mut open)
        .show(ctx, |ui| {
            padded(ui, |ui| {
                ui.horizontal_top(|ui| {
                    let bottom = self.output_preview(ui);
                    ui.vertical(|ui| {
                        // At least wide enough that the checkbox labels don't wrap; rows
                        // that need more widen the column.
                        ui.set_min_width(250.0);
                        self.export_formats(ui);
                        let s = &self.export_settings;
                        let dpi = s.dpi as f32;
                        if let Some(t) = s.tiling() {
                            let [cols, rows] = t.grid(page_mm);
                            let [w, h] = render::pixel_size(t.sheet_mm, dpi);
                            ui.weak(tr_n!(
                                "EXPORT_SHEET_COUNT",
                                cols * rows,
                                cols = cols,
                                rows = rows,
                                w = w,
                                h = h
                            ));
                        } else {
                            let [w, h] = render::pixel_size(page_mm, dpi);
                            ui.weak(tr!(
                                "EXPORT_PIXEL_SIZE",
                                page = self.doc.page.label(self.doc.custom_page_mm),
                                w = w,
                                h = h
                            ));
                        }
                        let can = s.any_format() && self.export_job.is_none();
                        let (ok, cancel) = output_buttons(ui, bottom, tr!("START_EXPORT"), can);
                        go = ok;
                        close = cancel;
                    });
                })
            });
        });
        self.export_open = open && !close;
        if go {
            let name = self.project_name();
            self.request_file(
                ctx,
                Request {
                    purpose: Purpose::Export,
                    title: tr!("EXPORT_DIALOG_TITLE"),
                    save: true,
                    multiple: false,
                    filters: EXPORT_FILTERS,
                    default_name: name,
                },
            );
        }
    }

    /// Opens the Export window, in place of the Print window: they share their settings.
    pub(super) fn open_export(&mut self) {
        self.export_open = true;
        self.print_open = false;
        self.output_opened = true;
    }

    /// Opens the Print window, in place of the Export window; on Linux, asks CUPS for its
    /// printers again, in case one was added.
    pub(super) fn open_print(&mut self) {
        self.print_open = true;
        self.export_open = false;
        self.output_opened = true;
        #[cfg(not(windows))]
        {
            let printers = crate::export::printing::printers();
            if !printers.names.contains(&self.print_to.printer) {
                self.print_to.printer = printers
                    .default
                    .clone()
                    .or_else(|| printers.names.first().cloned())
                    .unwrap_or_default();
            }
            self.printers = Some(printers);
            self.borderless_papers = None;
        }
    }

    /// Whether the picked printer prints `paper` borderless; `None` while CUPS is asked.
    #[cfg(not(windows))]
    fn borderless_offered(&self, paper: &crate::export::printing::Paper) -> Option<bool> {
        self.borderless_papers
            .as_ref()
            .filter(|b| b.is_for(&self.print_to.printer))?
            .offers(paper)
    }

    /// Where and how to print on `paper`: borderless only where the printer offers it.
    #[cfg(not(windows))]
    pub(super) fn print_destination(
        &self,
        paper: &crate::export::printing::Paper,
    ) -> crate::export::printing::PrintTo {
        let mut to = self.print_to.clone();
        to.borderless &= self.borderless_offered(paper) == Some(true);
        to
    }

    /// The Borderless checkbox, unchecked and grayed out where the printer doesn't offer
    /// it for `paper`. What was picked is kept for a printer or a paper that does. Returns
    /// whether it can be printed: not while Borderless is picked and CUPS hasn't answered,
    /// or it would print with margins. It can be unchecked meanwhile, to print without
    /// waiting.
    #[cfg(not(windows))]
    fn borderless_checkbox(
        &mut self,
        ui: &mut egui::Ui,
        paper: &crate::export::printing::Paper,
    ) -> bool {
        let printer = &self.print_to.printer;
        if !self
            .borderless_papers
            .as_ref()
            .is_some_and(|b| b.is_for(printer))
        {
            self.borderless_papers = Some(crate::export::printing::BorderlessPapers::ask(
                printer,
                ui.ctx(),
            ));
        }
        let offered = self.borderless_offered(paper);
        let waiting = offered.is_none() && self.print_to.borderless;
        let can = offered == Some(true) || waiting;
        let mut on = can && self.print_to.borderless;
        let checkbox = ui
            .horizontal(|ui| {
                let checkbox = egui::Checkbox::new(&mut on, tr!("PRINT_BORDERLESS"));
                let checkbox = ui.add_enabled(can, checkbox);
                if waiting {
                    ui.spinner();
                }
                checkbox
            })
            .inner;
        if checkbox.changed() {
            self.print_to.borderless = on;
        }
        let checkbox = checkbox.on_hover_text(tr!("PRINT_BORDERLESS_HINT"));
        if offered == Some(false) {
            checkbox.on_disabled_hover_text(tr!("PRINT_BORDERLESS_NOT_OFFERED_HINT"));
        }
        offered.is_some() || !self.print_to.borderless
    }

    /// The printer to use, where the app picks it. Returns whether it can be printed.
    pub(super) fn print_controls(&mut self, ui: &mut egui::Ui) -> bool {
        #[cfg(not(windows))]
        {
            use crate::ui::tokens::{COLUMN_GAP, DIALOG_ROW_GAP};
            let printers = self.printers.clone().unwrap_or_default();
            let mut ready = true;
            if printers.names.is_empty() {
                crate::ui::callout::callout(
                    ui,
                    crate::ui::callout::Tone::Warning,
                    tr!("PRINT_NO_PRINTERS"),
                );
            } else {
                let grid = egui::Grid::new("print-to").spacing([COLUMN_GAP, DIALOG_ROW_GAP]);
                grid.show(ui, |ui| {
                    ui.label(tr!("PRINT_PRINTER"));
                    egui::ComboBox::from_id_salt("printer")
                        .selected_text(self.print_to.printer.as_str())
                        .show_ui(ui, |ui| {
                            for name in &printers.names {
                                ui.selectable_value(
                                    &mut self.print_to.printer,
                                    name.clone(),
                                    name.as_str(),
                                );
                            }
                        });
                    ui.end_row();
                    ui.label(tr!("PRINT_COPIES"));
                    ui.add(egui::DragValue::new(&mut self.print_to.copies).range(1..=99));
                    ui.end_row();
                });
                let paper = crate::export::printing::Paper::of(&self.doc, &self.export_settings);
                // As far below the grid as its rows are apart.
                ui.add_space(DIALOG_ROW_GAP - ui.spacing().item_spacing.y);
                ready = self.borderless_checkbox(ui, &paper);
            }
            ready && !self.print_to.printer.is_empty() && self.export_job.is_none()
        }
        #[cfg(windows)]
        {
            crate::ui::callout::callout(
                ui,
                crate::ui::callout::Tone::Info,
                tr!("PRINT_SYSTEM_DIALOG_HINT"),
            );
            self.export_job.is_none()
        }
    }

    /// The Print window: the preview, as in the Export window, and where to print.
    pub(super) fn print_window(&mut self, ctx: &egui::Context) {
        if !self.print_open {
            return;
        }
        let mut open = true;
        let mut go = false;
        let mut close = false;
        output_window(
            ctx,
            tr!("PRINT_WINDOW_TITLE"),
            "print_window",
            &mut self.output_opened,
        )
        .open(&mut open)
        .show(ctx, |ui| {
            padded(ui, |ui| {
                ui.horizontal_top(|ui| {
                    let bottom = self.output_preview(ui);
                    ui.vertical(|ui| {
                        ui.set_min_width(250.0);
                        let can = self.print_controls(ui);
                        self.marks_warning(ui);
                        let (ok, cancel) = output_buttons(ui, bottom, tr!("START_PRINT"), can);
                        go = ok;
                        close = cancel;
                    });
                })
            });
        });
        self.print_open = open && !close;
        if go {
            #[cfg(windows)]
            {
                self.print_pending = true;
            }
            #[cfg(not(windows))]
            self.start_print();
        }
    }
}
