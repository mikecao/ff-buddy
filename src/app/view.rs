use std::{path::Path, sync::atomic::Ordering::Relaxed};

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, ClickEvent, ClipboardItem, Context, Div, ElementId, ExternalPaths, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, px, relative, rgb,
};
use gpui_component::{
    Disableable as _, Sizable as _,
    button::{Button, ButtonCustomVariant, ButtonVariants as _},
    input::{Input, InputState},
    menu::{DropdownMenu as _, PopupMenuItem},
};

use super::{BACKGROUND, FfBuddy, Metadata, Operation, Outcome, Source, TEXT, ToolStatus};
use crate::FONT_SIZE;
use crate::media::{
    AudioCodec, AudioTracks, Container, ExportState, OutputSettings, Quality, VideoCodec,
};

const PANEL: u32 = 0x1a1f22;
const INSET: u32 = 0x151a1c;
const RAISED: u32 = 0x242b2e;
const HOVER: u32 = 0x2b3638;
const BORDER: u32 = 0x343e42;
const MUTED: u32 = 0xa6b4b5;
const ACCENT: u32 = 0xa9edcd;
const ACCENT_INK: u32 = 0x12271f;
const ACCENT_SURFACE: u32 = 0x253d35;
const ALERT: u32 = 0xffb7a7;

#[derive(Clone, Copy)]
pub(super) enum Control {
    Default,
    Active,
    Primary,
    Quiet,
}

pub(super) fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    style: Control,
    disabled: bool,
    cx: &App,
) -> Button {
    let (bg, fg, border, hover) = match style {
        Control::Default => (RAISED, TEXT, BORDER, HOVER),
        Control::Active => (ACCENT_SURFACE, ACCENT, 0x527968, 0x2e4d42),
        Control::Primary => (ACCENT, ACCENT_INK, ACCENT, 0xc7f7e0),
        Control::Quiet => (PANEL, MUTED, PANEL, HOVER),
    };
    Button::new(id)
        .child(
            div()
                .text_size(FONT_SIZE)
                .line_height(relative(1.0))
                .child(label.into()),
        )
        .custom(
            ButtonCustomVariant::new(cx)
                .color(rgb(bg).into())
                .foreground(rgb(fg).into())
                .border(rgb(border).into())
                .hover(rgb(hover).into())
                .active(rgb(hover).into()),
        )
        .disabled(disabled)
}

pub(super) fn caption(text: impl Into<SharedString>) -> Div {
    div().text_color(rgb(MUTED)).child(text.into())
}

fn panel_heading(text: impl Into<SharedString>) -> Div {
    div().font_weight(FontWeight::SEMIBOLD).child(text.into())
}

fn panel() -> Div {
    div()
        .flex()
        .flex_col()
        .min_h_0()
        .rounded(px(12.0))
        .border_1()
        .border_color(rgb(BORDER))
        .bg(rgb(PANEL))
        .p_4()
}

pub(super) fn horizontal() -> Div {
    div().flex().items_center()
}

pub(super) fn setting_row(label: &'static str, control: impl IntoElement) -> Div {
    horizontal()
        .gap_2()
        .justify_between()
        .child(caption(label))
        .child(control)
}

fn clip_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

fn time_label(seconds: f64) -> String {
    let millis = (seconds * 1000.0).round() as u64;
    let h = millis / 3_600_000;
    let m = millis / 60_000 % 60;
    let s = millis / 1000 % 60;
    let fraction = millis % 1000;
    let mut label = if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    };
    if fraction > 0 {
        let decimals = format!("{fraction:03}");
        label.push('.');
        label.push_str(decimals.trim_end_matches('0'));
    }
    label
}

fn export_status(state: &ExportState, cancelling: bool) -> (Option<u32>, String) {
    let progress = state.progress();
    let elapsed = state.elapsed().as_secs_f64();
    let percent = progress
        .fraction
        .map(|fraction| (fraction * 100.0).min(99.0) as u32);
    let mut details = Vec::new();
    if let Some(part) = progress.part {
        details.push(format!("Part {part} of 2"));
    }
    if let Some(pass) = progress.pass {
        details.push(format!("Pass {pass} of 2"));
    }
    if let Some(percent) = percent {
        details.push(format!("{percent}%"));
    }
    details.push(format!("Frames {}", progress.frames));
    details.push(format!("Elapsed {}", time_label(elapsed.floor())));
    if !cancelling {
        let remaining = progress
            .fraction
            .filter(|&fraction| {
                elapsed >= 1.0 && progress.frames > 0 && fraction > 0.0 && fraction < 1.0
            })
            .map_or_else(
                || "—".to_owned(),
                |fraction| time_label((elapsed * (1.0 - fraction) / fraction).ceil()),
            );
        details.push(format!("Est. remaining {remaining}"));
    }
    (percent, details.join("  ·  "))
}

impl FfBuddy {
    fn operations(&self, cx: &Context<Self>) -> Div {
        horizontal()
            .gap_1()
            .bg(rgb(PANEL))
            .rounded(px(9.0))
            .border_1()
            .border_color(rgb(BORDER))
            .p_1()
            .children(Operation::ALL.into_iter().map(|operation| {
                let style = if self.operation == operation {
                    Control::Active
                } else {
                    Control::Quiet
                };
                button(
                    operation.label(),
                    operation.label(),
                    style,
                    self.locked(),
                    cx,
                )
                .flex_1()
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.operation = operation;
                    view.outcome = Outcome::Idle;
                    cx.notify();
                }))
            }))
    }

    fn drop_zone(&self, cx: &Context<Self>) -> Div {
        let empty = self.sources.is_empty();
        let browse = button(
            "browse",
            "Browse files",
            Control::Default,
            self.locked(),
            cx,
        )
        .on_click(cx.listener(|view, _, _, cx| view.browse(cx)));
        let icon = horizontal()
            .size(px(44.0))
            .justify_center()
            .rounded(px(10.0))
            .border_1()
            .border_color(rgb(0x406154))
            .bg(rgb(ACCENT_SURFACE))
            .text_color(rgb(ACCENT))
            .text_size(px(25.0))
            .child("+");
        div()
            .flex()
            .flex_shrink_0()
            .rounded(px(9.0))
            .border_1()
            .border_dashed()
            .border_color(rgb(0x526568))
            .bg(rgb(INSET))
            .when(!self.locked(), |zone| {
                zone.drag_over::<ExternalPaths>(|style, _, _, _| {
                    style.bg(rgb(ACCENT_SURFACE)).border_color(rgb(ACCENT))
                })
            })
            .when(empty, |zone| {
                zone.flex_1()
                    .min_h(px(160.0))
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .child(icon)
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Drop video files here"),
                    )
            })
            .when(!empty, |zone| {
                zone.h(px(60.0))
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_3()
                    .child(caption("Drop more video files"))
            })
            .child(browse)
    }

    fn source_row(&self, index: usize, source: &Source, cx: &Context<Self>) -> Div {
        let id = source.id;
        let join = self.operation == Operation::Join;
        let selected = !join && self.selected == Some(id);
        let name = clip_name(&source.path);
        let detail = match &source.metadata {
            Metadata::Pending => "Waiting for FFmpeg".to_owned(),
            Metadata::Checking => "Reading video metadata…".to_owned(),
            Metadata::Invalid(_) => "Could not read video".to_owned(),
            Metadata::Ready(clip) => {
                let (width, height) = clip.dimensions;
                let length = clip
                    .duration
                    .map(time_label)
                    .unwrap_or_else(|| "Unknown duration".to_owned());
                let mut detail = format!("{width} × {height}  ·  {length}");
                if let Some(codec) = &clip.video_codec {
                    detail.push_str("  ·  ");
                    detail.push_str(&codec.to_ascii_uppercase());
                }
                detail
            }
        };
        let tooltip = match &source.metadata {
            Metadata::Invalid(error) => error.clone(),
            _ => source.path.display().to_string(),
        };
        let choose = button(
            ("source", id),
            name,
            Control::Quiet,
            join || self.locked(),
            cx,
        )
        .small()
        .compact()
        .max_w_full()
        .text_ellipsis()
        .tooltip(tooltip.clone())
        .on_click(cx.listener(move |view, _, window, cx| view.select(Some(id), window, cx)));
        let info = div()
            .flex()
            .flex_1()
            .flex_col()
            .min_w_0()
            .items_start()
            .child(choose)
            .child(
                caption(detail)
                    .text_ellipsis()
                    .when(matches!(source.metadata, Metadata::Invalid(_)), |text| {
                        text.text_color(rgb(ALERT))
                    }),
            );

        horizontal()
            .gap_2()
            .px_2()
            .py_2()
            .rounded(px(7.0))
            .border_1()
            .border_color(rgb(if selected { 0x527968 } else { BORDER }))
            .bg(rgb(PANEL))
            .when(join, |row| {
                row.child(
                    horizontal()
                        .w(px(24.0))
                        .justify_center()
                        .child(caption((index + 1).to_string())),
                )
            })
            .child(info)
            .when(join, |row| {
                row.child(
                    button(
                        ("up", id),
                        "↑",
                        Control::Quiet,
                        index == 0 || self.locked(),
                        cx,
                    )
                    .small()
                    .tooltip("Move clip up")
                    .on_click(cx.listener(move |view, _, _, cx| view.move_source(id, -1, cx))),
                )
                .child(
                    button(
                        ("down", id),
                        "↓",
                        Control::Quiet,
                        index + 1 == self.sources.len() || self.locked(),
                        cx,
                    )
                    .small()
                    .tooltip("Move clip down")
                    .on_click(cx.listener(move |view, _, _, cx| view.move_source(id, 1, cx))),
                )
            })
            .child(
                button(("remove", id), "×", Control::Quiet, self.locked(), cx)
                    .small()
                    .tooltip("Remove file")
                    .on_click(cx.listener(move |view, _, window, cx| view.remove(id, window, cx))),
            )
    }

    fn source_panel(&self, cx: &Context<Self>) -> Div {
        let count = self.sources.len();
        let clear = button(
            "clear-sources",
            "Clear all",
            Control::Default,
            count == 0 || self.locked(),
            cx,
        )
        .small()
        .on_click(cx.listener(|view, _, window, cx| view.clear_sources(window, cx)));
        panel()
            .flex_1()
            .min_w_0()
            .gap_3()
            .child(
                horizontal()
                    .justify_between()
                    .gap_2()
                    .child(panel_heading("Source files"))
                    .child(
                        horizontal()
                            .gap_2()
                            .child(caption(if count == 1 {
                                "1 file".to_owned()
                            } else {
                                format!("{count} files")
                            }))
                            .child(clear),
                    ),
            )
            .child(self.drop_zone(cx))
            .when(count > 0, |card| {
                card.child(
                    div()
                        .id("source-list")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .child(
                            div().flex().flex_col().gap_2().children(
                                self.sources
                                    .iter()
                                    .enumerate()
                                    .map(|(index, source)| self.source_row(index, source, cx)),
                            ),
                        ),
                )
            })
    }

    fn time_input(&self, label: &'static str, input: &gpui::Entity<InputState>) -> Div {
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .gap_1()
            .child(caption(label))
            .child(
                Input::new(input)
                    .w_full()
                    .text_size(FONT_SIZE)
                    .disabled(self.locked()),
            )
    }

    pub(super) fn option_menu<T: Copy + PartialEq + 'static>(
        &self,
        id: &'static str,
        selected: T,
        options: impl IntoIterator<Item = (T, String)>,
        set: impl Fn(&mut Self, T) + Clone + 'static,
        cx: &Context<Self>,
    ) -> AnyElement {
        let options: Vec<_> = options.into_iter().collect();
        let selected_label = options
            .iter()
            .find(|(value, _)| *value == selected)
            .map_or("Choose", |(_, label)| label.as_str());
        let trigger = button(
            id,
            format!("{selected_label}  ▾"),
            Control::Default,
            self.locked(),
            cx,
        )
        .small()
        .min_w(px(120.0))
        .max_w(px(186.0))
        .text_ellipsis();
        if self.locked() {
            return trigger.into_any_element();
        }

        let view = cx.weak_entity();
        trigger
            .dropdown_menu(move |mut menu, _, _| {
                menu = menu.scrollable(true).max_w(px(320.0));
                for (value, label) in &options {
                    let value = *value;
                    let marker = if value == selected { "• " } else { "  " };
                    let view = view.clone();
                    let set = set.clone();
                    let option = format!("{marker}{label}");
                    menu = menu.item(
                        PopupMenuItem::element(move |_, _| {
                            div().text_size(FONT_SIZE).child(option.clone())
                        })
                        .on_click(move |_, _, cx| {
                            let _ = view.update(cx, |view, cx| {
                                if !view.locked() {
                                    set(view, value);
                                    view.outcome = Outcome::Idle;
                                    cx.notify();
                                }
                            });
                        }),
                    );
                }
                menu
            })
            .into_any_element()
    }

    fn audio_settings(&self, settings: OutputSettings, cx: &Context<Self>) -> Div {
        let join = self.operation == Operation::Join;
        let allow_copy = self.operation == Operation::Encode;
        let selected = self.selected_clip();
        if !join && selected.is_some_and(|clip| clip.audio.is_empty()) {
            return caption("This clip has no audio tracks.");
        }

        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(setting_row(
                "Audio codec",
                self.option_menu(
                    "audio-codec",
                    settings.audio,
                    AudioCodec::ALL
                        .into_iter()
                        .filter(|codec| {
                            settings.container.supports_audio(*codec)
                                && (allow_copy || *codec != AudioCodec::Copy)
                        })
                        .map(|codec| (codec, codec.label().to_owned())),
                    |view, codec| view.output.set_audio(codec),
                    cx,
                ),
            ))
            .when(settings.audio != AudioCodec::None && !join, |group| {
                group.when_some(
                    selected.filter(|clip| clip.audio.len() > 1),
                    |group, clip| {
                        let track_options = clip.audio.iter().enumerate().map(|(index, track)| {
                            let mut label = format!("Track {}", index + 1);
                            if let Some(language) = track
                                .language
                                .as_deref()
                                .filter(|language| *language != "und")
                            {
                                label.push_str(&format!(" · {language}"));
                            }
                            if let Some(title) = &track.title {
                                label.push_str(&format!(" · {title}"));
                            }
                            if let Some(codec) = &track.codec {
                                label.push_str(&format!(" · {}", codec.to_ascii_uppercase()));
                            }
                            if let Some(channels) = track.channels {
                                label.push_str(&format!(" · {channels} ch"));
                            }
                            (AudioTracks::Track(index), label)
                        });
                        let options = std::iter::once((AudioTracks::All, "All tracks".to_owned()))
                            .chain(track_options);
                        group.child(setting_row(
                            "Audio tracks",
                            self.option_menu(
                                "audio-tracks",
                                settings.tracks,
                                options,
                                |view, tracks| view.output.tracks = tracks,
                                cx,
                            ),
                        ))
                    },
                )
            })
            .when(!settings.audio.bitrates().is_empty(), |group| {
                group.child(setting_row(
                    "Audio bitrate",
                    self.option_menu(
                        "audio-bitrate",
                        settings.bitrate,
                        settings
                            .audio
                            .bitrates()
                            .iter()
                            .map(|&bitrate| (bitrate, format!("{bitrate} kbps"))),
                        |view, bitrate| {
                            let codec = view.output_settings().audio;
                            view.output.set_audio(codec);
                            view.output.bitrate = bitrate;
                        },
                        cx,
                    ),
                ))
            })
    }

    fn settings_panel(&self, cx: &Context<Self>) -> impl IntoElement {
        let selected = self.selected_clip();
        let duration = selected.and_then(|clip| clip.duration).map(time_label);
        let label = format!("{} settings", self.operation.label());
        let settings = self.output_settings();
        let allow_copy = self.operation == Operation::Encode;
        let stream_copy = self.stream_copy_edit();
        panel()
            .id("settings")
            .w(px(355.0))
            .flex_shrink_0()
            .overflow_y_scroll()
            .gap_4()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(panel_heading(label))
                    .child(caption(self.operation.description())),
            )
            .when(self.operation == Operation::Trim, |card| {
                card.child(
                    horizontal()
                        .gap_2()
                        .child(self.time_input("Start time", &self.start).flex_1())
                        .child(self.time_input("End time", &self.end).flex_1()),
                )
            })
            .when(self.operation == Operation::Split, |card| {
                card.child(self.time_input("Split at", &self.split_at).flex_shrink_0())
            })
            .when(
                matches!(self.operation, Operation::Trim | Operation::Split),
                |card| {
                    let hint = duration.map_or_else(
                        || "Use seconds or HH:MM:SS.".to_owned(),
                        |duration| format!("Clip length {duration} · Use seconds or HH:MM:SS."),
                    );
                    card.child(caption(hint))
                },
            )
            .child(div().flex().flex_col().gap_2()
                .when(!allow_copy, |group| {
                    group.child(setting_row("Processing", self.option_menu(
                        "edit-processing", stream_copy,
                        [(false, "Re-encode".to_owned()), (true, "Stream copy".to_owned())],
                        |view, copy| view.copy_edit = copy, cx,
                    )))
                })
                .child(setting_row("Container", self.option_menu(
                    "container", settings.container,
                    Container::ALL.into_iter().map(|container| (container, container.label().to_owned())),
                    |view, container| view.output.set_container(container), cx,
                )))
                .when(!stream_copy, |group| group.child(setting_row("Video codec", self.option_menu(
                    "video-codec", settings.video,
                    VideoCodec::ALL.into_iter()
                        .filter(|codec| settings.container.supports_video(*codec) && (allow_copy || *codec != VideoCodec::Copy))
                        .filter(|codec| self.has_video_encoder(*codec))
                        .map(|codec| (codec, codec.label().to_owned())),
                    |view, codec| view.output.video = codec, cx,
                ))))
                .children(self.output_depth_setting(settings.video, cx))
                .when(matches!(settings.video, VideoCodec::Vp9 | VideoCodec::Av1), |group| {
                    group.child(setting_row("Video quality", self.option_menu(
                        "video-quality", settings.quality,
                        Quality::ALL.into_iter().map(|quality| (quality, quality.label().to_owned())),
                        |view, quality| view.output.quality = quality, cx,
                    )))
                })
                .when(settings.video.configurable(), |group| {
                    group.child(self.encoder_settings(settings, cx))
                })
            )
            .when(!stream_copy, |card| {
                card.child(div().h(px(1.0)).flex_shrink_0().bg(rgb(BORDER)))
                    .child(self.audio_settings(settings, cx))
            })
            .when(
                allow_copy && settings.container == Container::Mkv && selected.is_some_and(|clip| clip.has_extras),
                |card| card.child(setting_row("Subtitles & attachments", self.option_menu(
                    "copy-extras", settings.copy_extras,
                    [(false, "Omit".to_owned()), (true, "Copy".to_owned())],
                    |view, copy| view.output.copy_extras = copy, cx,
                ))),
            )
            .when(self.operation == Operation::Join && !stream_copy, |card| {
                card.child(caption("Fitted to 1920 × 1080 at 30 fps. Join uses the first audio track of each clip."))
            })
            .when(stream_copy, |card| {
                let hint = match self.operation {
                    Operation::Trim => "Trim can start at an earlier keyframe.",
                    Operation::Split => "Split uses the first keyframe at or after the requested time.",
                    Operation::Join => "All clips must have matching stream layouts and compatible video and audio settings.",
                    Operation::Encode => unreachable!(),
                };
                card.child(caption(format!("Copies video and all audio tracks. {hint}")))
            })
    }

    fn footer(&self, cx: &Context<Self>) -> Div {
        let (mut title, mut description) = match &self.tools {
            ToolStatus::Checking => (
                "Checking installed tools",
                "Looking for ffmpeg and ffprobe on PATH.".to_owned(),
            ),
            ToolStatus::Ready(tools) => {
                let version = &tools.version;
                let hint = if self.sources.is_empty() {
                    "Add videos to begin."
                } else if self.operation == Operation::Join {
                    "Add at least two readable clips to join."
                } else {
                    "Select a readable video from the source list."
                };
                if self.can_export() {
                    let destination = if self.operation == Operation::Split {
                        "Choose a folder for the two parts when you export."
                    } else {
                        "Choose a filename when you export."
                    };
                    ("Ready to export", destination.to_owned())
                } else {
                    ("Waiting for input", format!("{hint}  ·  FFmpeg {version}"))
                }
            }
            ToolStatus::Missing(error) => ("FFmpeg unavailable", error.clone()),
        };
        let mut color = TEXT;
        let mut action = None;
        let mut percent = None;
        match &self.outcome {
            Outcome::Idle => {}
            Outcome::Complete(paths) => {
                title = if paths.len() == 1 {
                    "Export complete"
                } else {
                    "Both parts exported"
                };
                description = paths
                    .iter()
                    .map(|path| clip_name(path))
                    .collect::<Vec<_>>()
                    .join("  ·  ");
                color = ACCENT;
                let path = paths[0].clone();
                action = Some(
                    button(
                        "show-output",
                        "Show output",
                        Control::Default,
                        self.locked(),
                        cx,
                    )
                    .on_click(move |_, _, cx| cx.reveal_path(&path)),
                );
            }
            Outcome::Cancelled => {
                title = "Export cancelled";
                description = "Temporary files were removed.".to_owned();
            }
            Outcome::Problem(label, error) => {
                title = label;
                description = error.clone();
                color = ALERT;
                let error = error.clone();
                action = Some(
                    button(
                        "copy-error",
                        "Copy details",
                        Control::Default,
                        self.locked(),
                        cx,
                    )
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(error.clone()));
                    }),
                );
            }
        }
        if let Some(state) = &self.running {
            let cancelling = state.cancelled.load(Relaxed);
            title = if cancelling {
                "Cancelling export…"
            } else if self.stream_copy_edit() {
                "Copying streams…"
            } else {
                "Exporting video…"
            };
            (percent, description) = export_status(state, cancelling);
            action = Some(
                button("cancel-export", "Cancel", Control::Default, cancelling, cx)
                    .on_click(cx.listener(|view, _, _, cx| view.cancel_export(cx))),
            );
        } else if self.dialog_open {
            title = "Waiting for file picker";
            description = "Finish choosing a path in the system dialog.".to_owned();
        }
        let settings = self.output_settings();
        let remux = self.operation == Operation::Encode
            && self
                .selected_clip()
                .is_some_and(|clip| clip.is_remux(settings));
        let export = button(
            "export",
            if remux {
                "Remux video"
            } else {
                self.operation.export_label()
            },
            Control::Primary,
            !self.can_export(),
            cx,
        )
        .large()
        .min_w(px(132.0))
        .on_click(cx.listener(|view, _: &ClickEvent, _, cx| view.choose_destination(cx)));
        let status = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap_1()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(color))
                    .child(title),
            )
            .child(
                div()
                    .id("export-message")
                    .max_h(px(48.0))
                    .overflow_y_scroll()
                    .child(caption(description).whitespace_normal()),
            )
            .when_some(percent, |status, n| {
                status.child(
                    div().h(px(4.0)).bg(rgb(RAISED)).rounded_full().child(
                        div()
                            .h_full()
                            .w(relative(n as f32 / 100.0))
                            .bg(rgb(ACCENT))
                            .rounded_full(),
                    ),
                )
            });
        horizontal()
            .gap_4()
            .rounded(px(10.0))
            .border_1()
            .border_color(rgb(BORDER))
            .bg(rgb(PANEL))
            .px_4()
            .py_3()
            .child(status)
            .children(action)
            .when(matches!(self.tools, ToolStatus::Missing(_)), |bar| {
                bar.child(
                    button("retry-tools", "Retry", Control::Default, self.locked(), cx)
                        .on_click(cx.listener(|view, _, _, cx| view.check_tools(cx))),
                )
            })
            .when(self.running.is_none(), |bar| bar.child(export))
    }
}

impl Render for FfBuddy {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.prepare_encoder_form(window, cx);
        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(BACKGROUND))
            .text_color(rgb(TEXT))
            .text_size(FONT_SIZE)
            .p_5()
            .gap_4()
            .on_drop(cx.listener(|view, paths: &ExternalPaths, _, cx| {
                view.add_sources(paths.paths().to_vec(), cx);
            }))
            .child(self.operations(cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .gap_4()
                    .child(self.source_panel(cx))
                    .child(self.settings_panel(cx)),
            )
            .child(self.footer(cx))
    }
}
