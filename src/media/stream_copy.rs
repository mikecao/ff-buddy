use std::{
    io::Write as _,
    path::{Path, PathBuf, absolute},
};

use anyhow::{Context as _, Result, ensure};
use tempfile::{Builder, NamedTempFile, TempPath};

use super::{
    Clip, Container, Export, ExportState, OutputSettings, ProgressSpan, ffmpeg, ffmpeg_time,
    map_video_and_audio, publish_split,
};

pub(super) fn validate_join(clips: &[Clip], settings: OutputSettings) -> Result<()> {
    let (first, rest) = clips.split_first().context("Add clips to join.")?;
    for clip in clips {
        clip.validate_copy(settings)
            .with_context(|| format!("Check {}", clip.path.display()))?;
    }
    for clip in rest {
        let same_layout = first.video == clip.video
            && first.streams.len() == clip.streams.len()
            && first
                .streams
                .iter()
                .zip(&clip.streams)
                .all(|(a, b)| a.index == b.index && a.codec_type == b.codec_type);
        ensure!(
            same_layout,
            "{} has a different stream layout than {}. Use Re-encode to join these clips.",
            clip.path.display(),
            first.path.display()
        );
        for (a, b) in first.streams.iter().zip(&clip.streams) {
            if a.index == first.video || a.codec_type.as_deref() == Some("audio") {
                ensure!(
                    a.time_base.is_some() && a == b,
                    "{} has different settings for stream {} than {}. Use Re-encode to join these clips.",
                    clip.path.display(),
                    a.index,
                    first.path.display()
                );
            }
        }
    }
    Ok(())
}

impl Export {
    pub(super) fn split_copy(
        &self,
        clip: &Clip,
        at: f64,
        duration: f64,
        outputs: [PathBuf; 2],
        state: &ExportState,
    ) -> Result<Vec<PathBuf>> {
        ensure!(
            outputs.iter().all(|path| !path.exists()),
            "That output already exists. Choose another folder."
        );
        let folder = Builder::new()
            .prefix(".ff-buddy-")
            .tempdir_in(&self.destination)
            .context("Could not create a temporary folder for the split")?;
        let extension = self.settings.container.extension();
        let mut command = ffmpeg("empty_output_stream");
        command
            .current_dir(folder.path())
            .args(["-xerror", "-i"])
            .arg(absolute(&clip.path)?);
        map_video_and_audio(&mut command, clip, clip.audio_tracks(self.settings));
        command
            .args([
                "-map_chapters",
                "-1",
                "-c",
                "copy",
                "-f",
                "segment",
                "-reference_stream",
                "v:0",
                "-reset_timestamps",
                "1",
                "-segment_times",
            ])
            .arg(ffmpeg_time(at));
        if self.settings.container == Container::Mp4 {
            command.args(["-segment_format_options", "movflags=+faststart"]);
        }
        command.arg(format!("part-%d.{extension}"));
        Self::run_command(command, ProgressSpan::whole(duration), None, state)?;

        let first = folder.path().join(format!("part-0.{extension}"));
        let second = folder.path().join(format!("part-1.{extension}"));
        ensure!(
            second.is_file(),
            "No video keyframe was found at or after the split time. Choose an earlier time or use Re-encode."
        );
        publish_split(
            [
                TempPath::try_from_path(first)?,
                TempPath::try_from_path(second)?,
            ],
            outputs,
            state,
        )
    }

    pub(super) fn join_copy(
        &self,
        clips: &[Clip],
        staged: &Path,
        state: &ExportState,
    ) -> Result<()> {
        let first = clips.first().context("Add clips to join.")?;
        let mut list = NamedTempFile::new().context("Could not create the join file list")?;
        writeln!(list, "ffconcat version 1.0")?;
        for clip in clips {
            let path = absolute(&clip.path)?;
            let path = path.to_str().context("Join requires Unicode file paths.")?;
            ensure!(
                !path.contains(['\r', '\n']),
                "Join file paths cannot contain line breaks."
            );
            // Use an explicit file URL so FFmpeg won't resolve the path against the list's folder.
            writeln!(list, "file 'file:{}'", path.replace('\'', "'\\''"))?;
        }
        let list = list.into_temp_path();
        let mut command = ffmpeg("empty_output_stream");
        command
            .args([
                "-f",
                "concat",
                "-safe",
                "0",
                "-protocol_whitelist",
                "file",
                "-i",
            ])
            .arg(&list);
        let tracks = first.audio_tracks(self.settings);
        map_video_and_audio(&mut command, first, tracks);
        command.args(["-c:v", "copy"]);
        self.settings
            .append_audio_and_container(&mut command, !tracks.is_empty());
        command.arg(staged);
        let duration = clips.iter().map(|clip| clip.duration).sum::<Option<f64>>();
        // Concatenated audio can have overlapping decode timestamps at a boundary.
        // FFmpeg can adjust them, but actual errors can leave a partial output.
        let errors = Self::run_command(
            command,
            ProgressSpan::whole(duration.unwrap_or(0.0)),
            None,
            state,
        )?;
        ensure!(
            errors.trim().is_empty(),
            "FFmpeg reported a join error.\n{errors}"
        );
        Ok(())
    }
}
