use std::{
    collections::{HashMap, HashSet},
    process::Command,
};

use anyhow::{Context as _, Result, ensure};

use super::{Container, OutputSettings, VideoCodec};

pub type Values = HashMap<&'static str, String>;

#[derive(Default)]
pub struct EncoderHelp {
    switches: HashSet<String>,
    pixels: HashSet<String>,
    choices: HashSet<String>,
}

impl EncoderHelp {
    pub(super) fn parse(help: &str) -> Self {
        let mut result = Self::default();
        for line in help.lines() {
            let line = line.trim();
            if let Some(pixels) = line.strip_prefix("Supported pixel formats:") {
                result
                    .pixels
                    .extend(pixels.split_whitespace().map(str::to_owned));
            } else if let Some(word) = line.split_whitespace().next() {
                if word.starts_with('-') {
                    result.switches.insert(word.to_owned());
                } else if line
                    .split_whitespace()
                    .nth(1)
                    .is_some_and(|value| value.parse::<i64>().is_ok())
                {
                    result.choices.insert(word.to_owned());
                }
            }
        }
        result
    }

    pub fn supports(&self, switch: &str) -> bool {
        self.switches.contains(switch)
    }
}

pub type Choices = &'static [(&'static str, &'static str)];

#[derive(Clone, Copy)]
pub enum Control {
    Menu(Choices),
    Integer(u32, u32),
    Decimal(f64, f64),
    Text(&'static str),
}

pub struct Field {
    pub key: &'static str,
    pub label: &'static str,
    pub control: Control,
    pub quick: bool,
}

impl Field {
    pub fn placeholder(&self) -> &'static str {
        match self.control {
            Control::Text(hint) => hint,
            _ => "Auto",
        }
    }

    fn argument(&self, value: &str) -> Result<String> {
        let value = value.trim();
        if value.is_empty() {
            return Ok(String::new());
        }
        let label = self.label;
        match self.control {
            Control::Integer(min, max) => {
                let number = value
                    .parse::<u32>()
                    .ok()
                    .filter(|n| (min..=max).contains(n))
                    .with_context(|| {
                        format!("Enter a whole number from {min} to {max} for {label}.")
                    })?;
                Ok(number.to_string())
            }
            Control::Decimal(min, max) => {
                let number = value
                    .parse::<f64>()
                    .ok()
                    .filter(|n| (min..=max).contains(n))
                    .with_context(|| format!("Enter a number from {min} to {max} for {label}."))?;
                Ok(number.to_string())
            }
            Control::Menu(choices) => {
                ensure!(
                    choices.iter().any(|(key, _)| *key == value),
                    "Choose a supported value for {label}."
                );
                Ok(value.to_owned())
            }
            Control::Text(_) => Ok(value.to_owned()),
        }
    }
}

const AUTO: (&str, &str) = ("", "Auto");
const TOGGLE: Choices = &[AUTO, ("1", "On"), ("0", "Off")];
const SOFTWARE_RATE: Choices = &[
    ("crf", "CRF · constant quality"),
    ("abr", "Average bitrate"),
    ("two-pass", "Two-pass bitrate"),
    ("qp", "Constant QP"),
    ("lossless", "Lossless"),
];
const NVENC_RATE: Choices = &[
    ("cq", "CQ · constant quality"),
    ("vbr", "Variable bitrate"),
    ("cbr", "Constant bitrate"),
    ("qp", "Constant QP"),
    ("lossless", "Lossless"),
];
const X_PRESETS: Choices = &[
    ("ultrafast", "Ultrafast"),
    ("superfast", "Superfast"),
    ("veryfast", "Veryfast"),
    ("faster", "Faster"),
    ("fast", "Fast"),
    ("medium", "Medium"),
    ("slow", "Slow"),
    ("slower", "Slower"),
    ("veryslow", "Veryslow"),
    ("placebo", "Placebo"),
];
const NV_PRESETS: Choices = &[
    ("p1", "P1 · fastest"),
    ("p2", "P2"),
    ("p3", "P3"),
    ("p4", "P4 · balanced"),
    ("p5", "P5"),
    ("p6", "P6"),
    ("p7", "P7 · slowest"),
];
const X264_TUNES: Choices = &[
    ("", "None"),
    ("film", "Film"),
    ("animation", "Animation"),
    ("grain", "Grain"),
    ("stillimage", "Still image"),
    ("fastdecode", "Fast decode"),
    ("zerolatency", "Zero latency"),
    ("psnr", "PSNR"),
    ("ssim", "SSIM"),
];
const X265_TUNES: Choices = &[
    ("", "None"),
    ("animation", "Animation"),
    ("grain", "Grain"),
    ("fastdecode", "Fast decode"),
    ("zerolatency", "Zero latency"),
    ("psnr", "PSNR"),
    ("ssim", "SSIM"),
];
const NV_TUNES: Choices = &[
    ("", "Default"),
    ("hq", "High quality"),
    ("ll", "Low latency"),
    ("ull", "Ultra-low latency"),
];
const X264_PROFILES: Choices = &[
    AUTO,
    ("baseline", "Baseline"),
    ("main", "Main"),
    ("high", "High"),
];
const X264_10_PROFILES: Choices = &[AUTO, ("high10", "High 10")];
const MAIN: Choices = &[AUTO, ("main", "Main")];
const MAIN10: Choices = &[AUTO, ("main10", "Main 10")];
const MAIN12: Choices = &[AUTO, ("main12", "Main 12")];
const EIGHT_BIT: Choices = &[("8", "8-bit")];
const TEN_BIT: Choices = &[("8", "8-bit"), ("10", "10-bit")];
const TWELVE_BIT: Choices = &[("8", "8-bit"), ("10", "10-bit"), ("12", "12-bit")];
const H264_LEVELS: Choices = &[
    AUTO,
    ("1.0", "1.0"),
    ("1b", "1b"),
    ("1.1", "1.1"),
    ("1.2", "1.2"),
    ("1.3", "1.3"),
    ("2.0", "2.0"),
    ("2.1", "2.1"),
    ("2.2", "2.2"),
    ("3.0", "3.0"),
    ("3.1", "3.1"),
    ("3.2", "3.2"),
    ("4.0", "4.0"),
    ("4.1", "4.1"),
    ("4.2", "4.2"),
    ("5.0", "5.0"),
    ("5.1", "5.1"),
    ("5.2", "5.2"),
    ("6.0", "6.0"),
    ("6.1", "6.1"),
    ("6.2", "6.2"),
];
const HEVC_LEVELS: Choices = &[
    AUTO,
    ("1.0", "1.0"),
    ("2.0", "2.0"),
    ("2.1", "2.1"),
    ("3.0", "3.0"),
    ("3.1", "3.1"),
    ("4.0", "4.0"),
    ("4.1", "4.1"),
    ("5.0", "5.0"),
    ("5.1", "5.1"),
    ("5.2", "5.2"),
    ("6.0", "6.0"),
    ("6.1", "6.1"),
    ("6.2", "6.2"),
];
const AQ: Choices = &[
    AUTO,
    ("0", "0 · off"),
    ("1", "1 · variance"),
    ("2", "2 · auto-variance"),
    ("3", "3 · dark bias"),
];
const X265_AQ: Choices = &[
    AUTO,
    ("0", "0 · off"),
    ("1", "1 · variance"),
    ("2", "2 · auto-variance"),
    ("3", "3 · dark bias"),
    ("4", "4 · edge-aware"),
];

pub fn rate_default(codec: VideoCodec) -> &'static str {
    if codec.nvenc() { "cq" } else { "crf" }
}

pub fn quality_default(codec: VideoCodec) -> &'static str {
    match codec {
        VideoCodec::H264 => "23",
        VideoCodec::H265 => "26",
        _ => "28",
    }
}

pub fn preset_default(codec: VideoCodec) -> &'static str {
    if codec.nvenc() { "p4" } else { "medium" }
}

pub fn depth_choices(codec: VideoCodec, help: &EncoderHelp) -> Choices {
    let ten_pixel = if codec.nvenc() {
        "p010le"
    } else {
        "yuv420p10le"
    };
    if !help.pixels.contains(ten_pixel)
        || (codec == VideoCodec::NvH264 && !help.choices.contains("high10"))
    {
        EIGHT_BIT
    } else if codec == VideoCodec::H265 && help.pixels.contains("yuv420p12le") {
        TWELVE_BIT
    } else {
        TEN_BIT
    }
}

pub fn output_depth(choices: Choices, requested: Option<&str>) -> &'static str {
    let supported = |wanted: &str| {
        choices
            .iter()
            .find_map(|&(depth, _)| (depth == wanted).then_some(depth))
    };
    requested
        .and_then(supported)
        .or_else(|| supported("10"))
        .unwrap_or("8")
}

pub fn fields(
    codec: VideoCodec,
    mode: &str,
    depth: &str,
    help: &EncoderHelp,
    join: bool,
) -> Vec<Field> {
    use Control::*;
    let mut fields = Vec::new();
    let mut field = |key, label, control, quick| {
        fields.push(Field {
            key,
            label,
            control,
            quick,
        })
    };
    let nv = codec.nvenc();
    let h264 = matches!(codec, VideoCodec::H264 | VideoCodec::NvH264);
    let hevc = matches!(codec, VideoCodec::H265 | VideoCodec::NvH265);
    let qp_max = if codec == VideoCodec::NvAv1 || codec == VideoCodec::H264 && depth == "10" {
        63
    } else {
        51
    };

    field(
        "mode",
        "Rate control",
        Menu(if nv { NVENC_RATE } else { SOFTWARE_RATE }),
        true,
    );
    match mode {
        "crf" => field(
            "quality",
            "Quality (CRF)",
            Decimal(0.0, qp_max as f64),
            true,
        ),
        "cq" => field("quality", "Quality (CQ)", Decimal(0.0, qp_max as f64), true),
        "qp" => field("qp", "Quantizer (QP)", Integer(0, qp_max), true),
        "abr" | "two-pass" | "vbr" | "cbr" => {
            field("bitrate", "Target (kbps)", Integer(1, 1_000_000), true)
        }
        _ => {}
    }
    if !nv || help.choices.contains("p4") {
        field(
            "-preset",
            "Preset",
            Menu(if nv { NV_PRESETS } else { X_PRESETS }),
            true,
        );
    }
    if mode != "lossless" && (!nv || help.supports("-tune")) {
        let tunes = match codec {
            VideoCodec::H264 => X264_TUNES,
            VideoCodec::H265 => X265_TUNES,
            _ => NV_TUNES,
        };
        field("-tune", "Tune", Menu(tunes), true);
    }

    let profiles = match (h264, depth) {
        (true, "10") => X264_10_PROFILES,
        (true, _) => X264_PROFILES,
        (false, "10") if hevc => MAIN10,
        (false, "12") if hevc => MAIN12,
        _ => MAIN,
    };
    if mode != "lossless" && (h264 || hevc) {
        field("-profile", "Profile", Menu(profiles), false);
    }
    if h264 {
        field("-level", "Level", Menu(H264_LEVELS), false);
    } else if hevc {
        field(
            if nv { "-level" } else { "level-idc" },
            "Level",
            Menu(HEVC_LEVELS),
            false,
        );
        field(
            if nv { "-tier" } else { "high-tier" },
            "Tier",
            Menu(if nv {
                &[("main", "Main"), ("high", "High")]
            } else {
                &[("0", "Main"), ("1", "High")]
            }),
            false,
        );
    }
    field(
        "-color_range",
        "Color range",
        Menu(&[AUTO, ("tv", "Limited"), ("pc", "Full")]),
        false,
    );
    field(
        "-color_primaries",
        "Color primaries",
        Menu(&[
            AUTO,
            ("bt709", "BT.709"),
            ("bt2020", "BT.2020"),
            ("smpte170m", "SMPTE 170M"),
        ]),
        false,
    );
    field(
        "-color_trc",
        "Transfer",
        Menu(&[
            AUTO,
            ("bt709", "BT.709"),
            ("smpte2084", "PQ"),
            ("arib-std-b67", "HLG"),
        ]),
        false,
    );
    field(
        "-colorspace",
        "Color matrix",
        Menu(&[
            AUTO,
            ("bt709", "BT.709"),
            ("bt2020nc", "BT.2020 non-constant"),
            ("smpte170m", "SMPTE 170M"),
        ]),
        false,
    );

    if !matches!(mode, "qp" | "lossless") {
        if mode != "cbr" {
            field("maxrate", "Peak (kbps)", Integer(1, 1_000_000), false);
        }
        field("bufsize", "VBV buffer (kbit)", Integer(1, 1_000_000), false);
    }
    field("-g", "GOP length", Integer(1, 1_000_000), false);
    field(
        "-bf",
        "B-frames",
        Integer(0, if nv { 4 } else { 16 }),
        false,
    );
    if nv {
        if mode == "qp" && NVENC_FRAME_QP.iter().all(|(key, _)| help.supports(key)) {
            for (key, label) in NVENC_FRAME_QP {
                field(key, label, Integer(0, qp_max), false);
            }
        }
        if !matches!(mode, "qp" | "lossless") {
            field(
                "-multipass",
                "NVENC multipass",
                Menu(&[
                    ("disabled", "Single pass"),
                    ("qres", "Quarter-res pass"),
                    ("fullres", "Full-res pass"),
                ]),
                false,
            );
        }
        field("-rc-lookahead", "Lookahead", Integer(0, 32), false);
        field("-dpb_size", "Decoded picture buffer", Integer(0, 16), false);
        field(
            "-b_ref_mode",
            "B-frame reference",
            Menu(&[
                AUTO,
                ("disabled", "Off"),
                ("each", "Each"),
                ("middle", "Middle"),
            ]),
            false,
        );
        field("-spatial-aq", "Spatial AQ", Menu(TOGGLE), false);
        field(
            "-aq-strength",
            "AQ strength (spatial)",
            Integer(1, 15),
            false,
        );
        field("-temporal-aq", "Temporal AQ", Menu(TOGGLE), false);
        field("-weighted_pred", "Weighted prediction", Menu(TOGGLE), false);
        field("-no-scenecut", "Disable scene cuts", Menu(TOGGLE), false);
        field("-strict_gop", "Strict GOP", Menu(TOGGLE), false);
        field("-zerolatency", "Zero latency", Menu(TOGGLE), false);
        field("-forced-idr", "Force IDR keyframes", Menu(TOGGLE), false);
        field("-aud", "Access unit delimiters", Menu(TOGGLE), false);
        field("-gpu", "GPU index", Integer(0, 63), false);
        field("-surfaces", "Concurrent surfaces", Integer(0, 64), false);
        fields.retain(|field| {
            !field.key.starts_with('-')
                || matches!(
                    field.key,
                    "-g" | "-bf"
                        | "-color_range"
                        | "-color_primaries"
                        | "-color_trc"
                        | "-colorspace"
                )
                || help.supports(field.key)
        });
    } else {
        field(
            "aq-mode",
            "AQ mode",
            Menu(if h264 { AQ } else { X265_AQ }),
            false,
        );
        field("aq-strength", "AQ strength", Decimal(0.0, 3.0), false);
        field("rc-lookahead", "Lookahead", Integer(0, 250), false);
        field("ref", "Reference frames", Integer(1, 16), false);
        field("scenecut", "Scene cut threshold", Integer(0, 100), false);
        field(
            "b-adapt",
            "Adaptive B-frames",
            Menu(&[AUTO, ("0", "Off"), ("1", "Fast"), ("2", "Full")]),
            false,
        );
        field(
            "b-pyramid",
            "B-frame pyramid",
            Menu(if h264 {
                &[
                    AUTO,
                    ("none", "Off"),
                    ("strict", "Strict"),
                    ("normal", "Normal"),
                ]
            } else {
                TOGGLE
            }),
            false,
        );
        field(
            "me",
            "Motion search",
            Menu(if h264 {
                &[
                    AUTO,
                    ("dia", "Diamond"),
                    ("hex", "Hexagon"),
                    ("umh", "Multi-hexagon"),
                    ("esa", "Exhaustive"),
                    ("tesa", "Hadamard exhaustive"),
                ]
            } else {
                &[
                    AUTO,
                    ("dia", "Diamond"),
                    ("hex", "Hexagon"),
                    ("umh", "Multi-hexagon"),
                    ("star", "Star"),
                    ("sea", "Successive elimination"),
                    ("full", "Full"),
                ]
            }),
            false,
        );
        field(
            "subme",
            "Subpixel refinement",
            Integer(0, if h264 { 11 } else { 7 }),
            false,
        );
        field(
            if h264 { "mbtree" } else { "cutree" },
            if h264 { "MB-tree" } else { "CU-tree" },
            Menu(TOGGLE),
            false,
        );
        field(
            "deblock",
            "Deblocking",
            Menu(&[AUTO, ("true", "On"), ("false", "Off")]),
            false,
        );
        if h264 {
            field(
                "trellis",
                "Trellis",
                Menu(&[
                    AUTO,
                    ("0", "Off"),
                    ("1", "Final encode"),
                    ("2", "All decisions"),
                ]),
                false,
            );
        } else {
            field("psy-rd", "Psy-RD", Decimal(0.0, 5.0), false);
            field("psy-rdoq", "Psy-RDOQ", Decimal(0.0, 50.0), false);
            field(
                "rdoq-level",
                "RDOQ level",
                Menu(&[AUTO, ("0", "Off"), ("1", "Level 1"), ("2", "Level 2")]),
                false,
            );
            field("sao", "SAO", Menu(TOGGLE), false);
            if help.supports("-dolbyvision") && !join {
                field(
                    "-dolbyvision",
                    "Dolby Vision RPU",
                    Menu(&[("0", "Off"), ("1", "Preserve source")]),
                    false,
                );
            }
        }
        field(
            "extra",
            if h264 {
                "Extra x264 parameters"
            } else {
                "Extra x265 parameters"
            },
            Text("key=value:key=value"),
            false,
        );
    }
    fields
}

const NVENC_FRAME_QP: [(&str, &str); 3] = [
    ("-init_qpI", "I-frame QP"),
    ("-init_qpP", "P-frame QP"),
    ("-init_qpB", "B-frame QP"),
];

pub struct VideoArguments {
    args: Vec<String>,
    params: Vec<String>,
    params_option: &'static str,
    pub pixel_format: &'static str,
    pub two_pass: bool,
}

impl VideoArguments {
    pub fn new(
        settings: OutputSettings,
        values: &Values,
        help: &EncoderHelp,
        join: bool,
    ) -> Result<Self> {
        let codec = settings.video;
        let depth = output_depth(
            depth_choices(codec, help),
            values.get("depth").map(String::as_str),
        );
        let mut result = Self {
            args: vec!["-c:v".into(), codec.encoder().into()],
            params: Vec::new(),
            params_option: if codec == VideoCodec::H264 {
                "-x264-params"
            } else {
                "-x265-params"
            },
            pixel_format: match (codec.nvenc(), depth) {
                (true, "10") => "p010le",
                (false, "10") => "yuv420p10le",
                (false, "12") => "yuv420p12le",
                _ => "yuv420p",
            },
            two_pass: false,
        };
        if codec == VideoCodec::Copy {
            return Ok(result);
        }
        if codec.configurable() {
            result.configure(codec, depth, values, help, join)?;
        } else {
            let crf = match codec {
                VideoCodec::Vp9 => settings.quality.crf([24, 32, 38]),
                _ => settings.quality.crf([23, 32, 40]),
            };
            result.arg("-crf", crf.to_string());
            result.arg("-b:v", "0");
            if codec == VideoCodec::Vp9 {
                result.arg("-deadline", "good");
            }
            result.arg(
                "-cpu-used",
                if codec == VideoCodec::Vp9 { "2" } else { "6" },
            );
            result.arg("-row-mt", "1");
        }
        result.arg("-pix_fmt", result.pixel_format);
        if settings.container == Container::Mp4
            && matches!(codec, VideoCodec::H265 | VideoCodec::NvH265)
        {
            result.arg("-tag:v", "hvc1");
        }
        Ok(result)
    }

    fn configure(
        &mut self,
        codec: VideoCodec,
        depth: &str,
        values: &Values,
        help: &EncoderHelp,
        join: bool,
    ) -> Result<()> {
        let nv = codec.nvenc();
        let get = |key| values.get(key).map_or("", String::as_str);
        let mode = values
            .get("mode")
            .map_or(rate_default(codec), String::as_str);
        let fields = fields(codec, mode, depth, help, join);
        let mut checked = HashMap::new();
        for field in &fields {
            let mut value = get(field.key);
            if value.is_empty() {
                value = match field.key {
                    "quality" => quality_default(codec),
                    "qp" => "23",
                    "bitrate" => "5000",
                    "-preset" => preset_default(codec),
                    "-dolbyvision" => "0",
                    _ => "",
                };
            }
            checked.insert(field.key, field.argument(value)?);
        }
        let get = |key| checked.get(key).map_or("", String::as_str);
        match mode {
            "crf" => self.arg("-crf", get("quality")),
            "abr" | "two-pass" => self.arg("-b:v", format!("{}k", get("bitrate"))),
            "cq" => {
                self.arg("-rc", "vbr");
                self.arg("-cq", get("quality"));
                self.arg("-b:v", "0");
            }
            "cbr" | "vbr" => {
                let bitrate = format!("{}k", get("bitrate"));
                self.arg("-rc", mode);
                self.arg("-b:v", &bitrate);
                if mode == "cbr" {
                    self.arg("-maxrate", &bitrate);
                    if get("bufsize").is_empty() {
                        self.arg("-bufsize", bitrate);
                    }
                }
            }
            "qp" => {
                if nv {
                    self.arg("-rc", "constqp");
                }
                let base = get("qp");
                if nv && NVENC_FRAME_QP.iter().any(|(key, _)| !get(key).is_empty()) {
                    for (key, _) in NVENC_FRAME_QP {
                        let value = get(key);
                        self.arg(key, if value.is_empty() { base } else { value });
                    }
                } else {
                    self.arg("-qp", base);
                }
            }
            "lossless" if codec == VideoCodec::H265 => self.params.push("lossless=1".into()),
            "lossless" if codec == VideoCodec::H264 => self.arg("-qp", "0"),
            "lossless" => {
                self.arg("-tune", "lossless");
                self.arg("-rc", "constqp");
                self.arg("-qp", "0");
            }
            _ => unreachable!(),
        }
        self.two_pass = mode == "two-pass";
        let peak = get("maxrate");
        let buffer = get("bufsize");
        if !nv {
            ensure!(
                peak.is_empty() == buffer.is_empty(),
                "Set both peak bitrate and VBV buffer for software encoding."
            );
        }
        if let (Ok(peak), Ok(target)) = (peak.parse::<u32>(), get("bitrate").parse::<u32>()) {
            ensure!(
                peak >= target,
                "Peak bitrate must be at least the target bitrate."
            );
        }
        if !peak.is_empty() {
            self.arg("-maxrate", format!("{peak}k"));
        }
        if !buffer.is_empty() {
            self.arg("-bufsize", format!("{buffer}k"));
        }
        if get("-dolbyvision") == "1" {
            ensure!(
                depth == "10",
                "Choose 10-bit output to preserve Dolby Vision RPU."
            );
        }
        ensure!(
            get("-aq-strength").is_empty() || get("-spatial-aq") == "1",
            "Turn on Spatial AQ to set NVENC AQ strength."
        );

        for field in fields {
            let value = get(field.key);
            if value.is_empty() {
                continue;
            }
            match field.key {
                "mode" | "quality" | "bitrate" | "qp" | "maxrate" | "bufsize" | "-init_qpI"
                | "-init_qpP" | "-init_qpB" => {}
                "extra" => self.params.push(value.to_owned()),
                "-profile" => self.arg("-profile:v", value),
                "-level" => self.arg("-level:v", value),
                key if key.starts_with('-') => self.arg(key, value),
                key => self.params.push(format!("{key}={value}")),
            }
        }
        Ok(())
    }

    fn arg(&mut self, key: &str, value: impl Into<String>) {
        self.args.push(key.to_owned());
        self.args.push(value.into());
    }

    pub(super) fn append(&self, command: &mut Command, pass: Option<(u8, &str)>) {
        command.args(self.arguments(pass));
    }

    fn arguments(&self, pass: Option<(u8, &str)>) -> Vec<String> {
        let mut args = self.args.clone();
        let mut params = self.params.clone();
        if let Some((pass, stats)) = pass {
            // Quote the path for FFmpeg's colon-separated dictionary parser.
            let stats = stats.replace('\'', "'\\''");
            params.push(format!("pass={pass}:stats='{stats}'"));
        }
        if !params.is_empty() {
            args.extend([self.params_option.to_owned(), params.join(":")]);
        }
        args
    }

    pub fn preview(&self) -> String {
        self.arguments(None)
            .iter()
            .map(|arg| {
                if arg
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-_:.".contains(&byte))
                {
                    arg.to_owned()
                } else {
                    format!("'{}'", arg.replace('\'', "''"))
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    }
}
