# Recoder

Recoder is a desktop app for encoding, remuxing, trimming, splitting, and joining videos. It uses the FFmpeg and FFprobe executables on your system. The interface is built with GPUI.

## Build and run on Windows

- Install Rust 1.91 or newer with the MSVC toolchain and Visual Studio C++ Build Tools. [Rust setup for Windows](https://rust-lang.github.io/rustup/installation/windows-msvc.html)
- Install an FFmpeg build with the encoders you want to use. Add the folder containing `ffmpeg.exe` and `ffprobe.exe` to `PATH`. [FFmpeg downloads](https://ffmpeg.org/download.html)

In a new PowerShell window, check that both tools are accessible, then launch Recoder from the project directory.

```powershell
ffmpeg -version
ffprobe -version
git clone https://github.com/mikecao/recoder.git
cd recoder
cargo dev
```

If you already have the source, run `cargo dev` from that directory.

Run `cargo release` to build `target\release\recoder.exe`. If GPUI cannot find `fxc.exe`, set `GPUI_FXC_PATH` to the full path to `fxc.exe` in your Windows SDK and rerun the build.

## Work with videos

Drop clips into the window or click **Browse files**. Select a clip for **Encode**, **Trim**, or **Split**. **Join** uses the clips in the order shown in the source list.

| Operation | What it does |
| --- | --- |
| **Encode** | Exports the selected clip to MP4, MKV, or WebM with separate video and audio settings. |
| **Remux** | In **Encode**, choose the destination container and set both codecs to **Copy / Mux** to copy the selected streams without re-encoding. Choose **All tracks** to keep every audio track. MKV can also copy subtitles and attachments. |
| **Trim** | Keeps the section between the start and end times. If Recoder knows the clip’s duration, you can leave the end blank to keep the rest of the clip. |
| **Split** | Cuts a clip with a known duration at one timestamp and exports two files to the folder you choose. |
| **Join** | Use the up and down controls to arrange the clips, then combine them into one video. With **Re-encode**, the output is 1920 × 1080 at 30 fps and uses the first audio track from each clip when audio is enabled. |

Enter timestamps as seconds, `MM:SS`, or `HH:MM:SS`. Fractional seconds are supported, for example `1:23.5`. Use **Re-encode** for precise cuts.

For **Trim**, **Split**, or **Join**, select **Processing → Stream copy** to copy the video and all audio tracks without re-encoding. A trim can start at an earlier keyframe, and a split starts its second part at the first keyframe at or after the requested time. Stream-copy joins require matching stream layouts, codecs, time bases, and other stream settings. Choose an output container that supports the copied streams. [FFmpeg concat and segment documentation](https://ffmpeg.org/ffmpeg-formats.html#concat)

Exports show progress and can be cancelled. Recoder protects existing output files from overwrite.

## Encoder settings

- **Video** covers x264 (H.264), x265 (HEVC), VP9, AV1, and the NVENC encoders available in your FFmpeg build. **Output depth** sits below **Video codec** and defaults to 10-bit when the encoder supports it. **Advanced video** exposes options such as profile, AQ, lookahead, and GOP structure. Use **Copy video arguments** to inspect the FFmpeg options Recoder generates.
- **Audio** can copy existing streams, omit audio, or encode to AAC, AC-3, E-AC-3, FLAC, MP3, Opus, or Vorbis, depending on the output container. You can select one or all source audio tracks for single-clip exports and set a bitrate for lossy encoding.
- **NVENC** requires an NVIDIA GPU and driver that support the selected codec and settings. Use `ffmpeg -encoders` to see the encoders in your build. For encoder-specific switches, use `ffmpeg -h encoder=hevc_nvenc` or substitute the encoder you want to check.

See [Encoder options](docs/encoder-options.md) for the StaxRip-to-FFmpeg mapping and Dolby Vision support.

## License

Recoder is distributed under the [MIT License](LICENSE). The bundled JetBrains Mono fonts are distributed under the [SIL Open Font License](assets/fonts/jetbrains-mono/OFL.txt).
