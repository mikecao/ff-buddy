mod encoder;
mod view;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, atomic::Ordering::Relaxed},
    time::Duration,
};

use anyhow::{Context as _, Result, ensure};
use gpui::{AppContext as _, Context, Entity, PathPromptOptions, Window};
use gpui_component::input::InputState;

use crate::media::{
    self, AudioTracks, Clip, Container, Edit, Export, ExportState, OutputSettings, VideoCodec,
    parse_time, video::VideoArguments,
};
use encoder::EncoderForm;

pub(crate) const BACKGROUND: u32 = 0x121618;
pub(crate) const TEXT: u32 = 0xecf1f0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Operation {
    Encode,
    Trim,
    Split,
    Join,
}

impl Operation {
    const ALL: [Self; 4] = [Self::Encode, Self::Trim, Self::Split, Self::Join];

    fn label(self) -> &'static str {
        match self {
            Self::Encode => "Encode",
            Self::Trim => "Trim",
            Self::Split => "Split",
            Self::Join => "Join",
        }
    }

    fn description(self) -> &'static str {
        match self {
            Self::Encode => "Re-encode or remux the selected clip.",
            Self::Trim => "Keep the section between two timestamps.",
            Self::Split => "Cut the selected clip into two files.",
            Self::Join => "Combine clips in the order shown on the left.",
        }
    }

    fn export_label(self) -> &'static str {
        match self {
            Self::Encode => "Encode video",
            Self::Trim => "Export trim",
            Self::Split => "Export both parts",
            Self::Join => "Join clips",
        }
    }
}

enum ToolStatus {
    Checking,
    Ready(media::Tools),
    Missing(String),
}

enum Metadata {
    Pending,
    Checking,
    Ready(Clip),
    Invalid(String),
}

struct Source {
    id: usize,
    path: PathBuf,
    metadata: Metadata,
}

enum Outcome {
    Idle,
    Complete(Vec<PathBuf>),
    Cancelled,
    Problem(&'static str, String),
}

pub struct FfBuddy {
    tools: ToolStatus,
    operation: Operation,
    copy_edit: bool,
    output: OutputSettings,
    encoders: HashMap<VideoCodec, EncoderForm>,
    show_advanced: bool,
    sources: Vec<Source>,
    next_source_id: usize,
    selected: Option<usize>,
    start: Entity<InputState>,
    end: Entity<InputState>,
    split_at: Entity<InputState>,
    dialog_open: bool,
    running: Option<Arc<ExportState>>,
    close_after_export: bool,
    outcome: Outcome,
}

impl FfBuddy {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut view = Self {
            tools: ToolStatus::Checking,
            operation: Operation::Encode,
            copy_edit: false,
            output: OutputSettings::default(),
            encoders: HashMap::new(),
            show_advanced: false,
            sources: Vec::new(),
            next_source_id: 0,
            selected: None,
            start: cx.new(|cx| InputState::new(window, cx).placeholder("0:00")),
            end: cx.new(|cx| InputState::new(window, cx).placeholder("End of clip")),
            split_at: cx.new(|cx| InputState::new(window, cx).placeholder("0:10")),
            dialog_open: false,
            running: None,
            close_after_export: false,
            outcome: Outcome::Idle,
        };
        view.check_tools(cx);
        view
    }

    fn check_tools(&mut self, cx: &mut Context<Self>) {
        self.tools = ToolStatus::Checking;
        cx.notify();
        let task = cx.background_spawn(async { media::check_tools() });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |view, cx| {
                view.tools = match result {
                    Ok(version) => ToolStatus::Ready(version),
                    Err(error) => ToolStatus::Missing(format!("{error:#}")),
                };
                view.probe_sources(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn browse(&mut self, cx: &mut Context<Self>) {
        if self.locked() {
            return;
        }
        self.dialog_open = true;
        cx.notify();
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Choose video files".into()),
        });
        cx.spawn(async move |this, cx| {
            let result = picker
                .await
                .context("The file picker closed unexpectedly")
                .flatten();
            let _ = this.update(cx, |view, cx| {
                view.dialog_open = false;
                match result {
                    Ok(Some(paths)) => view.add_sources(paths, cx),
                    Ok(None) => {}
                    Err(error) => view.report("Could not add files", error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn add_sources(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if self.locked() {
            return;
        }
        for path in paths {
            if self.sources.iter().any(|source| source.path == path) {
                continue;
            }
            let id = self.next_source_id;
            self.next_source_id += 1;
            self.sources.push(Source {
                id,
                path,
                metadata: Metadata::Pending,
            });
            self.selected.get_or_insert(id);
        }
        self.outcome = Outcome::Idle;
        self.probe_sources(cx);
        cx.notify();
    }

    fn probe_sources(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.tools, ToolStatus::Ready(_)) {
            return;
        }
        let paths: Vec<_> = self
            .sources
            .iter_mut()
            .filter(|source| matches!(source.metadata, Metadata::Pending))
            .map(|source| {
                source.metadata = Metadata::Checking;
                (source.id, source.path.clone())
            })
            .collect();
        if paths.is_empty() {
            return;
        }
        let executor = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            for (id, path) in paths {
                let metadata = match executor.spawn(async { media::probe(path) }).await {
                    Ok(clip) => Metadata::Ready(clip),
                    Err(error) => Metadata::Invalid(format!("{error:#}")),
                };
                if this
                    .update(cx, |view, cx| {
                        if let Some(source) = view.sources.iter_mut().find(|source| source.id == id)
                        {
                            source.metadata = metadata;
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    fn select(&mut self, id: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected != id {
            self.selected = id;
            if matches!(self.output.tracks, AudioTracks::Track(_)) {
                self.output.tracks = AudioTracks::Track(0);
            }
            for field in [&self.start, &self.end, &self.split_at] {
                field.update(cx, |input, cx| input.set_value("", window, cx));
            }
        }
        self.outcome = Outcome::Idle;
        cx.notify();
    }

    fn remove(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.sources.retain(|source| source.id != id);
        if self.selected == Some(id) {
            self.select(self.sources.first().map(|source| source.id), window, cx);
        }
        self.outcome = Outcome::Idle;
        cx.notify();
    }

    fn clear_sources(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked() || self.sources.is_empty() {
            return;
        }
        self.sources.clear();
        self.select(None, window, cx);
    }

    fn move_source(&mut self, id: usize, step: isize, cx: &mut Context<Self>) {
        if let Some(index) = self.sources.iter().position(|source| source.id == id)
            && let Some(target) = index.checked_add_signed(step)
            && target < self.sources.len()
        {
            self.sources.swap(index, target);
            self.outcome = Outcome::Idle;
            cx.notify();
        }
    }

    fn locked(&self) -> bool {
        self.dialog_open || self.running.is_some()
    }

    fn selected_clip(&self) -> Option<&Clip> {
        let source = self
            .sources
            .iter()
            .find(|source| Some(source.id) == self.selected)?;
        match &source.metadata {
            Metadata::Ready(clip) => Some(clip),
            _ => None,
        }
    }

    fn can_export(&self) -> bool {
        !self.locked()
            && matches!(self.tools, ToolStatus::Ready(_))
            && if self.operation == Operation::Join {
                self.sources.len() >= 2
                    && self
                        .sources
                        .iter()
                        .all(|source| matches!(source.metadata, Metadata::Ready(_)))
            } else {
                self.selected_clip().is_some()
            }
    }

    fn stream_copy_edit(&self) -> bool {
        self.operation != Operation::Encode && self.copy_edit
    }

    fn output_settings(&self) -> OutputSettings {
        let mut settings = self
            .output
            .for_conversion(self.operation == Operation::Encode);
        if self.stream_copy_edit() {
            settings.video = VideoCodec::Copy;
            settings.set_audio(media::AudioCodec::Copy);
            settings.tracks = AudioTracks::All;
        }
        settings
    }

    fn edit(&self, cx: &Context<Self>) -> Result<Edit> {
        if self.operation == Operation::Join {
            let clips = self
                .sources
                .iter()
                .filter_map(|source| match &source.metadata {
                    Metadata::Ready(clip) => Some(clip.clone()),
                    _ => None,
                })
                .collect::<Vec<_>>();
            ensure!(
                self.stream_copy_edit() || clips.iter().all(|clip| clip.duration.is_some()),
                "Every clip needs a known duration to join."
            );
            return Ok(Edit::Join(clips));
        }

        let clip = self
            .selected_clip()
            .context("Select a video file.")?
            .clone();
        match self.operation {
            Operation::Encode => Ok(Edit::Encode(clip)),
            Operation::Trim => {
                let start = self.start.read(cx).value();
                let end = self.end.read(cx).value();
                let start = if start.trim().is_empty() {
                    0.0
                } else {
                    parse_time(&start)?
                };
                let end = if end.trim().is_empty() {
                    clip.duration.context("Enter an end time for this clip.")?
                } else {
                    parse_time(&end)?
                };
                ensure!(end > start, "The end time must be after the start time.");
                ensure!(
                    clip.duration.is_none_or(|duration| end <= duration),
                    "The end time is beyond the clip's duration."
                );
                Ok(Edit::Trim { clip, start, end })
            }
            Operation::Split => {
                let at = parse_time(&self.split_at.read(cx).value())?;
                let end = clip
                    .duration
                    .context("This clip needs a known duration to split.")?;
                ensure!(
                    at > 0.0 && at < end,
                    "The split point must be inside the clip."
                );
                Ok(Edit::Split { clip, at, end })
            }
            Operation::Join => unreachable!(),
        }
    }

    fn choose_destination(&mut self, cx: &mut Context<Self>) {
        if !self.can_export() {
            return;
        }
        let edit = match self.edit(cx) {
            Ok(edit) => edit,
            Err(error) => {
                self.report("Check export settings", error);
                cx.notify();
                return;
            }
        };
        let settings = self.output_settings();
        if let Err(error) = edit.validate_copy(settings) {
            self.report("Check export settings", error);
            cx.notify();
            return;
        }
        let video = match self.video_arguments(settings, cx) {
            Ok(video) => video,
            Err(error) => {
                self.report("Check video settings", error);
                cx.notify();
                return;
            }
        };
        self.dialog_open = true;
        cx.notify();
        if matches!(edit, Edit::Split { .. }) {
            let picker = cx.prompt_for_paths(PathPromptOptions {
                files: false,
                directories: true,
                multiple: false,
                prompt: Some("Choose a folder for both parts".into()),
            });
            cx.spawn(async move |this, cx| {
                let result = picker
                    .await
                    .context("The folder picker closed unexpectedly")
                    .flatten()
                    .map(|paths| paths.and_then(|paths| paths.into_iter().next()));
                let _ = this.update(cx, |view, cx| {
                    view.start_export(edit, settings, video, result, cx)
                });
            })
            .detach();
        } else {
            let (clip, suffix) = match &edit {
                Edit::Encode(clip) if clip.is_remux(settings) => (clip, "remuxed"),
                Edit::Encode(clip) => (clip, "encoded"),
                Edit::Trim { clip, .. } => (clip, "trimmed"),
                Edit::Join(clips) => (&clips[0], "joined"),
                Edit::Split { .. } => unreachable!(),
            };
            let stem = clip
                .path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or("video");
            let container = settings.container;
            let name = format!("{stem}_{suffix}.{}", container.extension());
            let folder = clip.path.parent().unwrap_or_else(|| Path::new("."));
            let picker = cx.prompt_for_new_path(folder, Some(&name));
            cx.spawn(async move |this, cx| {
                let result = picker
                    .await
                    .context("The save dialog closed unexpectedly")
                    .flatten()
                    .and_then(|path| path.map(|path| with_extension(path, container)).transpose());
                let _ = this.update(cx, |view, cx| {
                    view.start_export(edit, settings, video, result, cx)
                });
            })
            .detach();
        }
    }

    fn start_export(
        &mut self,
        edit: Edit,
        settings: OutputSettings,
        video: VideoArguments,
        destination: Result<Option<PathBuf>>,
        cx: &mut Context<Self>,
    ) {
        self.dialog_open = false;
        cx.notify();
        let destination = match destination {
            Ok(Some(path)) => path,
            Ok(None) => return,
            Err(error) => {
                self.report("Check export destination", error);
                return;
            }
        };
        let state = Arc::new(ExportState::new());
        let export = Export {
            edit,
            settings,
            video,
            destination,
        };
        self.running = Some(state.clone());
        self.outcome = Outcome::Idle;
        let worker = state.clone();
        let task = cx.background_spawn(async move { export.run(&worker) });
        let executor = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let mut last_status = None;
            loop {
                executor.timer(Duration::from_millis(150)).await;
                let active = this.update(cx, |view, cx| {
                    if !view
                        .running
                        .as_ref()
                        .is_some_and(|running| Arc::ptr_eq(running, &state))
                    {
                        return false;
                    }
                    let status = (state.progress(), state.elapsed().as_secs());
                    if Some(status) != last_status {
                        last_status = Some(status);
                        cx.notify();
                    }
                    true
                });
                if !matches!(active, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |view, cx| {
                let cancelled = view
                    .running
                    .take()
                    .is_some_and(|state| state.cancelled.load(Relaxed));
                match result {
                    Ok(paths) => view.outcome = Outcome::Complete(paths),
                    Err(_) if cancelled => view.outcome = Outcome::Cancelled,
                    Err(error) => view.report("Export failed", error),
                }
                if view.close_after_export {
                    cx.quit();
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn report(&mut self, title: &'static str, error: anyhow::Error) {
        self.outcome = Outcome::Problem(title, format!("{error:#}"));
    }

    fn cancel_export(&mut self, cx: &mut Context<Self>) {
        if let Some(state) = &self.running {
            state.cancelled.store(true, Relaxed);
            cx.notify();
        }
    }

    pub fn can_close(&mut self, cx: &mut Context<Self>) -> bool {
        if self.running.is_some() {
            self.close_after_export = true;
            self.cancel_export(cx);
            return false;
        }
        true
    }
}

fn with_extension(mut path: PathBuf, output: Container) -> Result<PathBuf> {
    let extension = output.extension();
    if let Some(existing) = path.extension() {
        ensure!(
            existing
                .to_str()
                .is_some_and(|existing| existing.eq_ignore_ascii_case(extension)),
            "Use a .{extension} filename for this format."
        );
    } else {
        path.set_extension(extension);
    }
    Ok(path)
}
