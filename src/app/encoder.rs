use std::collections::HashMap;

use anyhow::{Result, ensure};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AppContext as _, ClipboardItem, Context, Div, Entity, ParentElement as _, Styled as _, Window,
    div, px,
};
use gpui_component::{
    Sizable as _,
    input::{Input, InputState},
};

use crate::{
    FONT_SIZE,
    media::{
        OutputSettings, VideoCodec,
        video::{self, Control, EncoderHelp, Field, Values, VideoArguments},
    },
};

use super::{
    Operation, Outcome, Recoder, ToolStatus,
    view::{self, button, caption, horizontal, setting_row},
};

#[derive(Default)]
pub(super) struct EncoderForm {
    choices: Values,
    inputs: HashMap<&'static str, Entity<InputState>>,
}

impl EncoderForm {
    fn mode(&self, codec: VideoCodec) -> &str {
        self.choices
            .get("mode")
            .map_or(video::rate_default(codec), String::as_str)
    }

    fn requested_depth(&self) -> Option<&str> {
        self.choices.get("depth").map(String::as_str)
    }
}

impl Recoder {
    pub(super) fn has_video_encoder(&self, codec: VideoCodec) -> bool {
        match &self.tools {
            ToolStatus::Ready(tools) => tools.has_encoder(codec),
            _ => !codec.nvenc(),
        }
    }

    fn encoder_help(&self, codec: VideoCodec) -> Option<&EncoderHelp> {
        match &self.tools {
            ToolStatus::Ready(tools) => tools.encoder_help(codec),
            _ => None,
        }
    }

    pub(super) fn prepare_encoder_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let codec = self.output_settings().video;
        if !codec.configurable() {
            return;
        }
        let default_help = EncoderHelp::default();
        let help = self.encoder_help(codec).unwrap_or(&default_help);
        let empty = EncoderForm::default();
        let form = self.encoders.get(&codec).unwrap_or(&empty);
        let fields = video::fields(
            codec,
            form.mode(codec),
            video::output_depth(video::depth_choices(codec, help), form.requested_depth()),
            help,
            self.operation == Operation::Join,
        );
        let form = self.encoders.entry(codec).or_default();
        for field in fields {
            if matches!(field.control, Control::Menu(_)) {
                continue;
            }
            let hint = field_hint(&field, codec);
            form.inputs
                .entry(field.key)
                .or_insert_with(|| cx.new(|cx| InputState::new(window, cx).placeholder(hint)));
        }
    }

    pub(super) fn video_arguments(
        &self,
        settings: OutputSettings,
        cx: &Context<Self>,
    ) -> Result<VideoArguments> {
        let codec = settings.video;
        ensure!(
            self.has_video_encoder(codec),
            "The installed FFmpeg has no {} encoder.",
            codec.label()
        );
        let mut values = Values::new();
        if let Some(form) = self.encoders.get(&codec) {
            values.clone_from(&form.choices);
            values.extend(
                form.inputs
                    .iter()
                    .map(|(&key, input)| (key, input.read(cx).value().to_string())),
            );
        }
        let default_help = EncoderHelp::default();
        VideoArguments::new(
            settings,
            &values,
            self.encoder_help(codec).unwrap_or(&default_help),
            self.operation == Operation::Join,
        )
    }

    pub(super) fn output_depth_setting(
        &self,
        codec: VideoCodec,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let choices = video::depth_choices(codec, self.encoder_help(codec)?);
        let requested = self
            .encoders
            .get(&codec)
            .and_then(EncoderForm::requested_depth);
        let selected = video::output_depth(choices, requested);
        if let [(_, label)] = choices {
            return Some(setting_row("Output depth", caption(*label)));
        }

        Some(setting_row(
            "Output depth",
            self.option_menu(
                "depth",
                selected,
                choices
                    .iter()
                    .map(|&(value, label)| (value, label.to_owned())),
                move |view, depth| {
                    let form = view.encoders.entry(codec).or_default();
                    form.choices.insert("depth", depth.to_owned());
                    if depth != selected {
                        form.choices.remove("-profile");
                    }
                },
                cx,
            ),
        ))
    }

    pub(super) fn encoder_settings(&self, settings: OutputSettings, cx: &Context<Self>) -> Div {
        let codec = settings.video;
        let Some(form) = self.encoders.get(&codec) else {
            return div();
        };
        if !self.has_video_encoder(codec) {
            return caption(format!(
                "{} is unavailable in the installed FFmpeg.",
                codec.label()
            ));
        }
        let default_help = EncoderHelp::default();
        let help = self.encoder_help(codec).unwrap_or(&default_help);
        let fields = video::fields(
            codec,
            form.mode(codec),
            video::output_depth(video::depth_choices(codec, help), form.requested_depth()),
            help,
            self.operation == Operation::Join,
        );
        let mut quick = Vec::new();
        let mut advanced = Vec::new();
        for field in fields {
            if field.quick {
                quick.push(self.encoder_field(codec, form, field, cx));
            } else if self.show_advanced {
                advanced.push(self.encoder_field(codec, form, field, cx));
            }
        }
        let toggle = button(
            "advanced-video",
            if self.show_advanced {
                "Hide advanced"
            } else {
                "Advanced video"
            },
            view::Control::Default,
            self.locked(),
            cx,
        )
        .small()
        .on_click(cx.listener(|view, _, _, cx| {
            view.show_advanced = !view.show_advanced;
            cx.notify();
        }));
        div()
            .flex()
            .flex_col()
            .gap_2()
            .children(quick)
            .child(horizontal().justify_between().gap_2().child(toggle).when(
                self.show_advanced,
                |row| {
                    row.child(
                        button(
                            "copy-video-args",
                            "Copy video arguments",
                            view::Control::Quiet,
                            self.locked(),
                            cx,
                        )
                        .small()
                        .on_click(cx.listener(|view, _, _, cx| {
                            match view.video_arguments(view.output_settings(), cx) {
                                Ok(video) => cx
                                    .write_to_clipboard(ClipboardItem::new_string(video.preview())),
                                Err(error) => {
                                    view.report("Check video settings", error);
                                    cx.notify();
                                }
                            }
                        })),
                    )
                },
            ))
            .children(advanced)
            .when(self.show_advanced, |panel| {
                panel
                    .child(caption(
                        "Color settings signal metadata. Match them to the source.",
                    ))
                    .when(codec.nvenc(), |panel| {
                        panel.child(caption(
                            "NVENC requires a compatible NVIDIA GPU and driver.",
                        ))
                    })
                    .when(
                        codec == VideoCodec::H265 && !help.supports("-dolbyvision"),
                        |panel| {
                            panel.child(caption(
                                "This FFmpeg build lacks x265 Dolby Vision RPU support.",
                            ))
                        },
                    )
            })
    }

    fn encoder_field(
        &self,
        codec: VideoCodec,
        form: &EncoderForm,
        field: Field,
        cx: &Context<Self>,
    ) -> Div {
        let Field {
            key,
            label,
            control,
            ..
        } = field;
        if let Control::Menu(items) = control {
            let initial = if key == "-preset" {
                video::preset_default(codec)
            } else {
                items[0].0
            };
            let value = form.choices.get(key).map_or(initial, String::as_str);
            let selected = items
                .iter()
                .find(|(key, _)| *key == value)
                .map_or(initial, |item| item.0);
            let options = items.iter().map(|&(value, name)| (value, name.to_owned()));
            return setting_row(
                label,
                self.option_menu(
                    key,
                    selected,
                    options,
                    move |view, value| {
                        if let Some(form) = view.encoders.get_mut(&codec) {
                            form.choices.insert(key, value.to_owned());
                        }
                        view.outcome = Outcome::Idle;
                    },
                    cx,
                ),
            );
        }
        let input = Input::new(&form.inputs[key])
            .text_size(FONT_SIZE)
            .small()
            .disabled(self.locked());
        if key == "extra" {
            return div()
                .flex()
                .flex_col()
                .gap_1()
                .child(caption(label))
                .child(input.w_full());
        }
        setting_row(label, input.w(px(132.0)))
    }
}

fn field_hint(field: &Field, codec: VideoCodec) -> &'static str {
    match field.key {
        "quality" => video::quality_default(codec),
        "qp" => "23",
        "bitrate" => "5000",
        _ => field.placeholder(),
    }
}
