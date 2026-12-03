use std::process::Command;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Container {
    Mp4,
    Mkv,
    Webm,
}

impl Container {
    pub const ALL: [Self; 3] = [Self::Mp4, Self::Mkv, Self::Webm];

    pub fn label(self) -> &'static str {
        match self {
            Self::Mp4 => "MP4",
            Self::Mkv => "MKV",
            Self::Webm => "WebM",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Mkv => "mkv",
            Self::Webm => "webm",
        }
    }

    pub fn supports_video(self, codec: VideoCodec) -> bool {
        self != Self::Webm
            || matches!(
                codec,
                VideoCodec::Copy | VideoCodec::Vp9 | VideoCodec::Av1 | VideoCodec::NvAv1
            )
    }

    pub fn supports_audio(self, codec: AudioCodec) -> bool {
        match self {
            Self::Mp4 => matches!(
                codec,
                AudioCodec::Copy
                    | AudioCodec::None
                    | AudioCodec::Aac
                    | AudioCodec::Ac3
                    | AudioCodec::Eac3
                    | AudioCodec::Mp3
            ),
            Self::Mkv => true,
            Self::Webm => matches!(
                codec,
                AudioCodec::Copy | AudioCodec::None | AudioCodec::Opus | AudioCodec::Vorbis
            ),
        }
    }

    fn default_video(self) -> VideoCodec {
        if self == Self::Webm {
            VideoCodec::Vp9
        } else {
            VideoCodec::H264
        }
    }

    fn default_audio(self) -> AudioCodec {
        if self == Self::Webm {
            AudioCodec::Opus
        } else {
            AudioCodec::Aac
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum VideoCodec {
    Copy,
    H264,
    H265,
    Vp9,
    Av1,
    NvH264,
    NvH265,
    NvAv1,
}

impl VideoCodec {
    pub const ALL: [Self; 8] = [
        Self::Copy,
        Self::H264,
        Self::H265,
        Self::Vp9,
        Self::Av1,
        Self::NvH264,
        Self::NvH265,
        Self::NvAv1,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Copy => "Copy / Mux",
            Self::H264 => "H.264 · x264",
            Self::H265 => "H.265 · x265",
            Self::Vp9 => "VP9",
            Self::Av1 => "AV1",
            Self::NvH264 => "H.264 · NVENC",
            Self::NvH265 => "H.265 · NVENC",
            Self::NvAv1 => "AV1 · NVENC",
        }
    }

    pub fn encoder(self) -> &'static str {
        match self {
            Self::Copy => "copy",
            Self::H264 => "libx264",
            Self::H265 => "libx265",
            Self::Vp9 => "libvpx-vp9",
            Self::Av1 => "libaom-av1",
            Self::NvH264 => "h264_nvenc",
            Self::NvH265 => "hevc_nvenc",
            Self::NvAv1 => "av1_nvenc",
        }
    }

    pub fn nvenc(self) -> bool {
        matches!(self, Self::NvH264 | Self::NvH265 | Self::NvAv1)
    }

    pub fn configurable(self) -> bool {
        self.nvenc() || matches!(self, Self::H264 | Self::H265)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Quality {
    High,
    Balanced,
    Small,
}

impl Quality {
    pub const ALL: [Self; 3] = [Self::High, Self::Balanced, Self::Small];

    pub fn label(self) -> &'static str {
        match self {
            Self::High => "High",
            Self::Balanced => "Balanced",
            Self::Small => "Small file",
        }
    }

    pub(super) fn crf(self, [high, balanced, small]: [u8; 3]) -> u8 {
        match self {
            Self::High => high,
            Self::Balanced => balanced,
            Self::Small => small,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AudioCodec {
    Copy,
    Aac,
    Ac3,
    Eac3,
    Flac,
    Mp3,
    Opus,
    Vorbis,
    None,
}

impl AudioCodec {
    pub const ALL: [Self; 9] = [
        Self::Copy,
        Self::Aac,
        Self::Ac3,
        Self::Eac3,
        Self::Flac,
        Self::Mp3,
        Self::Opus,
        Self::Vorbis,
        Self::None,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Copy => "Copy / Mux",
            Self::Aac => "AAC",
            Self::Ac3 => "AC-3",
            Self::Eac3 => "E-AC-3",
            Self::Flac => "FLAC",
            Self::Mp3 => "MP3",
            Self::Opus => "Opus",
            Self::Vorbis => "Vorbis",
            Self::None => "No audio",
        }
    }

    pub fn bitrates(self) -> &'static [u16] {
        match self {
            Self::Aac | Self::Mp3 => &[96, 128, 160, 192, 256, 320],
            Self::Ac3 | Self::Eac3 => &[192, 256, 384, 448, 512, 640],
            Self::Opus | Self::Vorbis => &[64, 96, 128, 160, 192, 256, 320],
            Self::Copy | Self::Flac | Self::None => &[],
        }
    }

    fn default_bitrate(self) -> u16 {
        match self {
            Self::Aac | Self::Vorbis => 160,
            Self::Mp3 => 192,
            Self::Ac3 | Self::Eac3 => 640,
            Self::Opus => 128,
            Self::Copy | Self::Flac | Self::None => 0,
        }
    }

    fn append_args(self, command: &mut Command, bitrate: u16) {
        let encoder = match self {
            Self::Copy => "copy",
            Self::Aac => "aac",
            Self::Ac3 => "ac3",
            Self::Eac3 => "eac3",
            Self::Flac => "flac",
            Self::Mp3 => "libmp3lame",
            Self::Opus => "libopus",
            Self::Vorbis => "libvorbis",
            Self::None => return,
        };
        command.args(["-c:a", encoder]);
        if bitrate > 0 {
            command.arg("-b:a").arg(format!("{bitrate}k"));
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AudioTracks {
    All,
    Track(usize),
}

#[derive(Clone, Copy)]
pub struct OutputSettings {
    pub container: Container,
    pub video: VideoCodec,
    pub quality: Quality,
    pub audio: AudioCodec,
    pub bitrate: u16,
    pub tracks: AudioTracks,
    pub copy_extras: bool,
}

impl Default for OutputSettings {
    fn default() -> Self {
        Self {
            container: Container::Mp4,
            video: VideoCodec::H264,
            quality: Quality::Balanced,
            audio: AudioCodec::Aac,
            bitrate: AudioCodec::Aac.default_bitrate(),
            tracks: AudioTracks::Track(0),
            copy_extras: false,
        }
    }
}

impl OutputSettings {
    pub fn set_container(&mut self, container: Container) {
        self.container = container;
        if !container.supports_video(self.video) {
            self.video = container.default_video();
        }
        if !container.supports_audio(self.audio) {
            self.set_audio(container.default_audio());
        }
    }

    pub fn set_audio(&mut self, codec: AudioCodec) {
        if self.audio != codec {
            self.audio = codec;
            self.bitrate = codec.default_bitrate();
        }
    }

    pub fn for_conversion(self, allow_copy: bool) -> Self {
        let mut settings = self;
        if !allow_copy {
            if settings.video == VideoCodec::Copy {
                settings.video = settings.container.default_video();
            }
            if settings.audio == AudioCodec::Copy {
                settings.set_audio(settings.container.default_audio());
            }
        }
        settings.copy_extras &= allow_copy && settings.container == Container::Mkv;
        settings
    }

    pub(super) fn append_audio_and_container(self, command: &mut Command, with_audio: bool) {
        if with_audio {
            self.audio.append_args(command, self.bitrate);
        }
        if self.container == Container::Mp4 {
            command.args(["-movflags", "+faststart"]);
        }
    }
}
