mod output;
mod stream_copy;
pub mod video;

pub use output::{AudioCodec, AudioTracks, Container, OutputSettings, Quality, VideoCodec};
use video::{EncoderHelp, VideoArguments};

use std::{
    collections::{HashMap, HashSet},
    ffi::OsStr,
    fmt::Write as _,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use tempfile::{Builder, TempPath};

#[derive(Clone)]
pub struct Clip {
    pub path: PathBuf,
    pub video: usize,
    pub video_codec: Option<String>,
    pub audio: Vec<AudioTrack>,
    pub has_extras: bool,
    pub dimensions: (u32, u32),
    pub duration: Option<f64>,
    streams: Vec<StreamFormat>,
}

#[derive(Clone)]
pub struct AudioTrack {
    index: usize,
    pub codec: Option<String>,
    pub channels: Option<u32>,
    pub language: Option<String>,
    pub title: Option<String>,
}

impl Clip {
    pub fn is_remux(&self, settings: OutputSettings) -> bool {
        settings.video == VideoCodec::Copy
            && (settings.audio == AudioCodec::Copy || self.audio_tracks(settings).is_empty())
    }

    fn audio_tracks(&self, settings: OutputSettings) -> &[AudioTrack] {
        if settings.audio == AudioCodec::None {
            return &[];
        }
        match settings.tracks {
            AudioTracks::All => &self.audio,
            AudioTracks::Track(index) => self.audio.get(index..=index).unwrap_or_default(),
        }
    }

    fn validate_copy(&self, settings: OutputSettings) -> Result<()> {
        if settings.container == Container::Webm {
            if settings.video == VideoCodec::Copy
                && let Some(codec) = &self.video_codec
            {
                ensure!(
                    matches!(codec.as_str(), "vp8" | "vp9" | "av1"),
                    "WebM cannot copy {codec} video. Choose a different container or video codec."
                );
            }
            if settings.audio == AudioCodec::Copy {
                for track in self.audio_tracks(settings) {
                    if let Some(codec) = &track.codec {
                        ensure!(
                            matches!(codec.as_str(), "opus" | "vorbis"),
                            "WebM cannot copy {codec} audio. Choose a different container, audio track, or audio codec."
                        );
                    }
                }
            }
        }
        Ok(())
    }
}

#[derive(Deserialize)]
struct Probe {
    streams: Vec<Stream>,
    format: Option<ProbeFormat>,
}

#[derive(Deserialize)]
struct ProbeFormat {
    duration: Option<String>,
}

#[derive(Deserialize)]
struct Stream {
    #[serde(flatten)]
    format: StreamFormat,
    duration: Option<String>,
    disposition: Option<Disposition>,
    tags: Option<StreamTags>,
    #[serde(default)]
    side_data_list: Vec<StreamSideData>,
}

#[derive(Clone, Deserialize, PartialEq, Eq)]
struct StreamFormat {
    index: usize,
    codec_type: Option<String>,
    codec_name: Option<String>,
    time_base: Option<String>,
    profile: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    pix_fmt: Option<String>,
    sample_aspect_ratio: Option<String>,
    color_space: Option<String>,
    color_transfer: Option<String>,
    color_primaries: Option<String>,
    color_range: Option<String>,
    sample_rate: Option<String>,
    channels: Option<u32>,
    channel_layout: Option<String>,
    extradata_hash: Option<String>,
    #[serde(skip)]
    rotation: i32,
}

#[derive(Deserialize)]
struct StreamSideData {
    rotation: Option<i32>,
}

#[derive(Deserialize)]
struct StreamTags {
    #[serde(alias = "LANGUAGE")]
    language: Option<String>,
    #[serde(alias = "TITLE")]
    title: Option<String>,
    #[serde(alias = "ROTATE")]
    rotate: Option<String>,
}

#[derive(Deserialize)]
struct Disposition {
    attached_pic: u8,
}

fn command(program: &str) -> Command {
    #[cfg(windows)]
    use std::os::windows::process::CommandExt as _;

    let mut command = Command::new(program);
    #[cfg(windows)]
    command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    command.stdin(Stdio::null());
    command
}

pub struct Tools {
    pub version: String,
    encoders: HashSet<String>,
    help: HashMap<VideoCodec, EncoderHelp>,
}

impl Tools {
    pub fn has_encoder(&self, codec: VideoCodec) -> bool {
        codec == VideoCodec::Copy || self.encoders.contains(codec.encoder())
    }

    pub fn encoder_help(&self, codec: VideoCodec) -> Option<&EncoderHelp> {
        self.help.get(&codec)
    }
}

pub fn check_tools() -> Result<Tools> {
    let mut version = None;
    for program in ["ffmpeg", "ffprobe"] {
        let output = command(program)
            .arg("-version")
            .output()
            .with_context(|| format!("Could not start {program}. Check that it is on PATH."))?;
        ensure!(output.status.success(), "{program} -version failed.");
        if program == "ffmpeg" {
            let stdout = String::from_utf8_lossy(&output.stdout);
            version = stdout.split_whitespace().nth(2).map(str::to_owned);
        }
    }
    let output = command("ffmpeg")
        .args(["-hide_banner", "-encoders"])
        .output()
        .context("Could not list FFmpeg encoders")?;
    ensure!(
        output.status.success(),
        "FFmpeg could not list its encoders."
    );
    let encoders: HashSet<_> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let flags = fields.next()?;
            let encoder = fields.next()?;
            (flags.starts_with('V') && flags.len() == 6 && encoder != "=")
                .then(|| encoder.to_owned())
        })
        .collect();
    let mut help = HashMap::new();
    for codec in VideoCodec::ALL
        .into_iter()
        .filter(|codec| encoders.contains(codec.encoder()))
    {
        let result = command("ffmpeg")
            .args([
                "-hide_banner",
                "-h",
                &format!("encoder={}", codec.encoder()),
            ])
            .output()
            .with_context(|| format!("Could not read {} encoder options", codec.label()))?;
        ensure!(
            result.status.success(),
            "FFmpeg could not read {} encoder options.",
            codec.label()
        );
        let stdout = String::from_utf8_lossy(&result.stdout);
        let stderr = String::from_utf8_lossy(&result.stderr);
        help.insert(codec, EncoderHelp::parse(&format!("{stdout}\n{stderr}")));
    }
    Ok(Tools {
        version: version.unwrap_or_else(|| "available".to_owned()),
        encoders,
        help,
    })
}

pub fn probe(path: PathBuf) -> Result<Clip> {
    ensure!(path.is_file(), "Choose a video file.");
    let output = command("ffprobe")
        .args([
            "-v",
            "error",
            "-show_data_hash",
            "sha256",
            "-show_entries",
            concat!(
                "format=duration:stream=index,codec_type,codec_name,width,height,duration,channels",
                ",time_base,profile,pix_fmt,sample_aspect_ratio,sample_rate,channel_layout,extradata_hash",
                ",color_space,color_transfer,color_primaries,color_range",
                ":stream_disposition=attached_pic:stream_tags=language,title,rotate:stream_side_data_list"
            ),
            "-of",
            "json",
            "-i",
        ])
        .arg(&path)
        .output()
        .context("Could not start ffprobe")?;
    ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    let metadata: Probe =
        serde_json::from_slice(&output.stdout).context("Could not read video metadata")?;
    let video = metadata
        .streams
        .iter()
        .find(|stream| {
            stream.format.codec_type.as_deref() == Some("video")
                && !stream
                    .disposition
                    .as_ref()
                    .is_some_and(|d| d.attached_pic == 1)
        })
        .context("No video stream found.")?;
    let audio = metadata
        .streams
        .iter()
        .filter(|stream| stream.format.codec_type.as_deref() == Some("audio"))
        .map(|stream| AudioTrack {
            index: stream.format.index,
            codec: stream.format.codec_name.clone(),
            channels: stream.format.channels,
            language: stream.tags.as_ref().and_then(|tags| tags.language.clone()),
            title: stream.tags.as_ref().and_then(|tags| tags.title.clone()),
        })
        .collect();
    let has_extras = metadata.streams.iter().any(|stream| {
        matches!(
            stream.format.codec_type.as_deref(),
            Some("subtitle" | "attachment")
        )
    });
    let duration = video
        .duration
        .as_deref()
        .and_then(positive_duration)
        .or_else(|| positive_duration(metadata.format?.duration.as_deref()?));
    Ok(Clip {
        path,
        video: video.format.index,
        video_codec: video.format.codec_name.clone(),
        audio,
        has_extras,
        dimensions: (
            video.format.width.unwrap_or(0),
            video.format.height.unwrap_or(0),
        ),
        duration,
        streams: metadata
            .streams
            .into_iter()
            .map(|mut stream| {
                stream.format.rotation = stream
                    .side_data_list
                    .into_iter()
                    .find_map(|data| data.rotation)
                    .or_else(|| stream.tags?.rotate?.parse().ok())
                    .unwrap_or(0)
                    .rem_euclid(360);
                stream.format
            })
            .collect(),
    })
}

fn positive_duration(value: &str) -> Option<f64> {
    let seconds: f64 = value.parse().ok()?;
    (seconds.is_finite() && seconds > 0.0 && seconds < 1.0e12).then_some(seconds)
}

pub fn parse_time(value: &str) -> Result<f64> {
    let invalid = "Enter seconds, MM:SS, or HH:MM:SS. Decimals are allowed in seconds.";
    let parts: Vec<_> = value.trim().split(':').collect();
    ensure!(parts.len() <= 3, "{invalid}");
    let mut total = 0.0;
    for (index, part) in parts.iter().enumerate() {
        let last = index + 1 == parts.len();
        ensure!(
            !part.is_empty()
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (last && byte == b'.')),
            "{invalid}"
        );
        let value: f64 = part.parse().context(invalid)?;
        ensure!(index == 0 || value < 60.0, "{invalid}");
        total = total * 60.0 + value;
    }
    ensure!(total.is_finite() && total < 1.0e12, "{invalid}");
    Ok((total * 1_000_000.0).round() / 1_000_000.0)
}

pub enum Edit {
    Encode(Clip),
    Trim { clip: Clip, start: f64, end: f64 },
    Split { clip: Clip, at: f64, end: f64 },
    Join(Vec<Clip>),
}

impl Edit {
    pub fn validate_copy(&self, settings: OutputSettings) -> Result<()> {
        match self {
            Self::Encode(clip) | Self::Trim { clip, .. } | Self::Split { clip, .. } => {
                clip.validate_copy(settings)
            }
            Self::Join(clips) if settings.video == VideoCodec::Copy => {
                stream_copy::validate_join(clips, settings)
            }
            Self::Join(_) => Ok(()),
        }
    }
}

pub struct Export {
    pub edit: Edit,
    pub settings: OutputSettings,
    pub video: VideoArguments,
    pub destination: PathBuf,
}

pub struct ExportState {
    pub cancelled: AtomicBool,
    started: Instant,
    progress: Mutex<ExportProgress>,
}

#[derive(Clone, Copy, Default, PartialEq)]
pub struct ExportProgress {
    pub frames: u64,
    pub fraction: Option<f64>,
    pub part: Option<u8>,
    pub pass: Option<u8>,
}

impl ExportState {
    pub fn new() -> Self {
        Self {
            cancelled: AtomicBool::new(false),
            started: Instant::now(),
            progress: Mutex::new(ExportProgress::default()),
        }
    }

    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    pub fn progress(&self) -> ExportProgress {
        *self.progress.lock().expect("export progress lock")
    }
}

#[derive(Clone, Copy)]
struct ProgressSpan {
    total: f64,
    offset: f64,
    length: f64,
    part: Option<u8>,
}

impl ProgressSpan {
    fn whole(duration: f64) -> Self {
        Self {
            total: duration,
            offset: 0.0,
            length: duration,
            part: None,
        }
    }

    fn fraction(self, seconds: f64, pass: Option<u8>) -> Option<f64> {
        if self.total <= 0.0 {
            return None;
        }
        let seconds = seconds.clamp(0.0, self.length);
        // Count each pass as half the work for its part of the video.
        let done = match pass {
            Some(1) => seconds / 2.0,
            Some(2) => (self.length + seconds) / 2.0,
            _ => seconds,
        };
        Some(((self.offset + done) / self.total).min(1.0))
    }
}

impl Export {
    pub fn run(&self, state: &ExportState) -> Result<Vec<PathBuf>> {
        if let Edit::Split { clip, at, end } = &self.edit {
            let first = split_path(&self.destination, &clip.path, 1, self.settings.container);
            let second = split_path(&self.destination, &clip.path, 2, self.settings.container);
            if self.settings.video == VideoCodec::Copy {
                return self.split_copy(clip, *at, *end, [first, second], state);
            }
            let first_stage = self.stage(&first)?;
            let second_stage = self.stage(&second)?;
            let second_length = end - at;
            self.encode(
                clip,
                0.0,
                Some(*at),
                &first_stage,
                ProgressSpan {
                    total: *end,
                    offset: 0.0,
                    length: *at,
                    part: Some(1),
                },
                state,
            )?;
            self.encode(
                clip,
                *at,
                Some(second_length),
                &second_stage,
                ProgressSpan {
                    total: *end,
                    offset: *at,
                    length: second_length,
                    part: Some(2),
                },
                state,
            )?;
            return publish_split([first_stage, second_stage], [first, second], state);
        }

        let output = &self.destination;
        let staged = self.stage(output)?;
        match &self.edit {
            Edit::Encode(clip) => {
                self.encode(
                    clip,
                    0.0,
                    None,
                    &staged,
                    ProgressSpan::whole(clip.duration.unwrap_or(0.0)),
                    state,
                )?;
            }
            Edit::Trim { clip, start, end } => {
                let length = end - start;
                self.encode(
                    clip,
                    *start,
                    Some(length),
                    &staged,
                    ProgressSpan::whole(length),
                    state,
                )?;
            }
            Edit::Join(clips) if self.settings.video == VideoCodec::Copy => {
                self.join_copy(clips, &staged, state)?;
            }
            Edit::Join(clips) => self.join(clips, &staged, state)?,
            Edit::Split { .. } => unreachable!(),
        }
        ensure!(!state.cancelled.load(Relaxed), "Export cancelled.");
        publish(staged, output)?;
        Ok(vec![output.clone()])
    }

    fn stage(&self, destination: &Path) -> Result<TempPath> {
        ensure!(
            !destination.exists(),
            "That output already exists. Choose another name or folder."
        );
        let folder = destination.parent().context("Choose an output folder")?;
        Ok(Builder::new()
            .prefix(".ff-buddy-")
            .suffix(&format!(".{}", self.settings.container.extension()))
            .tempfile_in(folder)
            .with_context(|| format!("Could not create a temporary file in {}", folder.display()))?
            .into_temp_path())
    }

    fn encode(
        &self,
        clip: &Clip,
        start: f64,
        length: Option<f64>,
        staged: &Path,
        progress: ProgressSpan,
        state: &ExportState,
    ) -> Result<()> {
        self.finish(staged, progress, state, |final_pass| {
            Ok(self.encode_command(clip, start, length, final_pass))
        })
    }

    fn encode_command(
        &self,
        clip: &Clip,
        start: f64,
        length: Option<f64>,
        final_pass: bool,
    ) -> Command {
        let tracks = if final_pass {
            clip.audio_tracks(self.settings)
        } else {
            &[]
        };
        let copy_extras = final_pass && self.settings.copy_extras && clip.has_extras;
        let mut command = ffmpeg(if copy_extras {
            "empty_output"
        } else {
            "empty_output_stream"
        });
        if start > 0.0 {
            command.arg("-ss").arg(ffmpeg_time(start));
        }
        command.arg("-i").arg(&clip.path);
        map_video_and_audio(&mut command, clip, tracks);
        if copy_extras {
            command.args([
                "-map", "0:s?", "-map", "0:t?", "-c:s", "copy", "-c:t", "copy",
            ]);
        }
        if let Some(length) = length {
            command.arg("-t").arg(ffmpeg_time(length));
        }
        if self.settings.video != VideoCodec::Copy {
            command.args(["-vf", "pad=ceil(iw/2)*2:ceil(ih/2)*2"]);
        } else if start > 0.0 {
            command.args(["-avoid_negative_ts", "make_zero"]);
        }
        if final_pass {
            self.settings
                .append_audio_and_container(&mut command, !tracks.is_empty());
        }
        command
    }

    fn join(&self, clips: &[Clip], staged: &Path, state: &ExportState) -> Result<()> {
        let frames = clips
            .iter()
            .map(|clip| {
                clip.duration
                    .map(|length| (length * 30.0).round().max(1.0))
                    .context("Joining requires a duration for every clip")
            })
            .collect::<Result<Vec<_>>>()?;
        let total = frames.iter().sum::<f64>() / 30.0;
        self.finish(staged, ProgressSpan::whole(total), state, |final_pass| {
            self.join_command(clips, &frames, final_pass)
        })
    }

    fn join_command(&self, clips: &[Clip], frames: &[f64], final_pass: bool) -> Result<Command> {
        let mut command = ffmpeg("empty_output_stream");
        let with_audio = final_pass
            && self.settings.audio != AudioCodec::None
            && clips.iter().any(|clip| !clip.audio.is_empty());
        let mut graph = String::new();
        let pixel_format = if self.video.pixel_format == "p010le" {
            "yuv420p10le"
        } else {
            self.video.pixel_format
        };
        // Normalize the picture and audio on each input before concatenating.
        // Count full frames so the audio ends at the same boundary.
        for (index, (clip, frames)) in clips.iter().zip(frames).enumerate() {
            command.arg("-i").arg(&clip.path);
            let duration = ffmpeg_time(frames / 30.0);
            write!(
                graph,
                "[{index}:{video}]setpts=PTS-STARTPTS,fps=30,\
                 scale=w='if(gte(dar,16/9),1920,max(2,trunc(1080*dar/2)*2))':\
                 h='if(gte(dar,16/9),max(2,trunc(1920/dar/2)*2),1080)',\
                 setsar=1,pad=1920:1080:(ow-iw)/2:(oh-ih)/2,format={pixel_format},\
                 tpad=stop_mode=clone:stop_duration={duration},trim=end_frame={frames}[v{index}];",
                video = clip.video,
            )?;
            if !with_audio {
                continue;
            }
            if let Some(track) = clip.audio.first() {
                write!(
                    graph,
                    "[{index}:{audio}]asetpts=PTS-STARTPTS,\
                     aresample=48000:async=1:first_pts=0,\
                     aformat=channel_layouts=stereo,apad,atrim=duration={duration}[a{index}];",
                    audio = track.index,
                )?;
            } else {
                write!(graph, "anullsrc=r=48000:cl=stereo:d={duration}[a{index}];")?;
            }
        }
        for index in 0..clips.len() {
            write!(graph, "[v{index}]")?;
            if with_audio {
                write!(graph, "[a{index}]")?;
            }
        }
        write!(
            graph,
            "concat=n={}:v=1:a={}[v]",
            clips.len(),
            u8::from(with_audio)
        )?;
        if with_audio {
            graph.push_str("[a]");
        }
        command
            .args(["-filter_complex_threads", "2", "-filter_complex"])
            .arg(graph)
            .args(["-map", "[v]"]);
        if with_audio {
            command.args(["-map", "[a]"]);
        }
        if final_pass {
            self.settings
                .append_audio_and_container(&mut command, with_audio);
        }
        Ok(command)
    }

    fn finish(
        &self,
        staged: &Path,
        progress: ProgressSpan,
        state: &ExportState,
        build: impl Fn(bool) -> Result<Command>,
    ) -> Result<()> {
        let mut final_command = build(true)?;
        if !self.video.two_pass {
            self.video.append(&mut final_command, None);
            final_command.arg(staged);
            return Self::run_command(final_command, progress, None, state).map(drop);
        }

        let stats_dir =
            tempfile::tempdir().context("Could not create the two-pass stats folder")?;
        let stats = stats_dir.path().join("video.stats");
        let stats = stats
            .to_str()
            .context("The two-pass stats path must be Unicode")?;
        #[cfg(windows)]
        let stats = &stats.replace('\\', "/");
        let mut first_command = build(false)?;
        self.video.append(&mut first_command, Some((1, stats)));
        first_command.args(["-f", "null", "-"]);
        Self::run_command(first_command, progress, Some(1), state)
            .context("Video analysis pass failed")?;
        self.video.append(&mut final_command, Some((2, stats)));
        final_command.arg(staged);
        Self::run_command(final_command, progress, Some(2), state)
            .context("Second video pass failed")?;
        Ok(())
    }

    fn run_command(
        mut command: Command,
        span: ProgressSpan,
        pass: Option<u8>,
        state: &ExportState,
    ) -> Result<String> {
        ensure!(!state.cancelled.load(Relaxed), "Export cancelled.");
        {
            let mut progress = state.progress.lock().expect("export progress lock");
            progress.frames = 0;
            progress.part = span.part;
            progress.pass = pass;
            if progress.fraction.is_some() {
                progress.fraction = span.fraction(0.0, pass);
            }
        }
        let mut child = command
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context("Could not start FFmpeg")?;
        let stdout = child.stdout.take().expect("piped stdout");
        let stderr = child.stderr.take().expect("piped stderr");
        let status = thread::scope(|scope| {
            scope.spawn(move || {
                let mut frames = None;
                let mut seconds = None;
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    match line.split_once('=') {
                        Some(("frame", value)) => frames = value.trim().parse::<u64>().ok(),
                        Some(("out_time_us", value)) => {
                            seconds = value
                                .trim()
                                .parse::<i64>()
                                .ok()
                                .map(|us| us as f64 / 1_000_000.0);
                        }
                        Some(("progress", _)) => {
                            let mut progress = state.progress.lock().expect("export progress lock");
                            if let Some(frames) = frames.take() {
                                progress.frames = progress.frames.max(frames);
                            }
                            if let Some(fraction) =
                                seconds.take().and_then(|s| span.fraction(s, pass))
                            {
                                progress.fraction =
                                    Some(fraction.max(progress.fraction.unwrap_or(0.0)));
                            }
                        }
                        _ => {}
                    }
                }
            });
            let errors = scope.spawn(move || {
                let mut tail = std::collections::VecDeque::with_capacity(8);
                for line in BufReader::new(stderr).split(b'\n').map_while(Result::ok) {
                    if tail.len() == 8 {
                        tail.pop_front();
                    }
                    tail.push_back(String::from_utf8_lossy(&line).trim().to_owned());
                }
                tail.into_iter().collect::<Vec<_>>().join("\n")
            });
            let status = loop {
                if state.cancelled.load(Relaxed) {
                    let _ = child.kill();
                    break child.wait();
                }
                match child.try_wait() {
                    Ok(Some(status)) => break Ok(status),
                    Ok(None) => thread::sleep(Duration::from_millis(80)),
                    Err(error) => {
                        let _ = child.kill();
                        let _ = child.wait();
                        break Err(error);
                    }
                }
            };
            (status, errors.join().unwrap_or_default())
        });
        ensure!(!state.cancelled.load(Relaxed), "Export cancelled.");
        let exit = status.0.context("Could not wait for FFmpeg")?;
        if !exit.success() {
            bail!("FFmpeg exited with {exit}.\n{}", status.1);
        }
        Ok(status.1)
    }
}

fn split_path(folder: &Path, input: &Path, part: u8, container: Container) -> PathBuf {
    let mut name = input
        .file_stem()
        .unwrap_or(OsStr::new("clip"))
        .to_os_string();
    name.push(format!("_part-{part:02}.{}", container.extension()));
    folder.join(name)
}

fn publish(staged: TempPath, destination: &Path) -> Result<()> {
    staged
        .persist_noclobber(destination)
        .with_context(|| format!("Could not save {}", destination.display()))
}

fn publish_split(
    [first_stage, second_stage]: [TempPath; 2],
    [first, second]: [PathBuf; 2],
    state: &ExportState,
) -> Result<Vec<PathBuf>> {
    ensure!(!state.cancelled.load(Relaxed), "Export cancelled.");
    publish(first_stage, &first)?;
    publish(second_stage, &second)
        .with_context(|| format!("Only the first part was saved, at {}", first.display()))?;
    Ok(vec![first, second])
}

fn map_video_and_audio(command: &mut Command, clip: &Clip, tracks: &[AudioTrack]) {
    command.arg("-map").arg(format!("0:{}", clip.video));
    for track in tracks {
        command.arg("-map").arg(format!("0:{}", track.index));
    }
}

fn ffmpeg(abort_on: &str) -> Command {
    let mut command = command("ffmpeg");
    command.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-nostdin",
        "-nostats",
        "-progress",
        "pipe:1",
        "-abort_on",
        abort_on,
        "-y",
    ]);
    command
}

fn ffmpeg_time(seconds: f64) -> String {
    format!("{seconds:.6}")
}
