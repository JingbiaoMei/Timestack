# Render sidecar: `<video>.tls.json`

Every finished render writes a small JSON file next to the video, named after the full video file name:
`Sunset_deflickered_3840x2160_30fps.mp4` gets `Sunset_deflickered_3840x2160_30fps.mp4.tls.json`. It records
where the video came from and how it was made, so other tools (for example a photo library) can link a
clip back to its source frames and settings. A cancelled or failed render writes no sidecar.

## Stability

- `schema` is always `"timelapse-studio/render"`; `schema_version` is an integer, currently **1**.
- Within one schema version, fields are only **added**, never renamed, removed or changed in meaning.
  Readers should ignore fields they don't know.
- A change that breaks readers increases `schema_version`.
- The file holds **no absolute paths**: only file names and paths relative to the sidecar's folder.
- `source.first_frame`, `source.last_frame`, `source.first_taken`, `source.last_taken` and
  `source.frame_count` are **always written**, including when `source.folder` is `null`: they are the key
  for finding the frames without a path. The `_taken` values are `null` only when the frame has no EXIF
  capture time.

## Fields (version 1)

| Field | Type | Meaning |
|---|---|---|
| `schema` | string | `"timelapse-studio/render"` |
| `schema_version` | int | `1` |
| `created` | string | When the render finished, ISO 8601 in UTC (`2026-12-11T14:03:22+00:00`) |
| `app.name`, `app.version` | string | `"Timelapse Studio"`, the app version that rendered it |
| `video.file` | string | The video's file name (same folder as the sidecar) |
| `video.codec` | string | `h264`, `h265` or `prores` |
| `video.width`, `video.height` | int | Pixel size |
| `video.fps` | number | Frame rate as chosen (e.g. `29.97`) |
| `video.frame_rate` | string | Exact rate given to the encoder (`"30"`, `"30000/1001"`) |
| `video.frames` | int | Number of frames in the video |
| `video.duration_s` | number | `frames / fps`, 3 decimals |
| `video.bit_depth` | int | `8` (H.264 / H.265) or `10` (ProRes) |
| `video.pixel_format` | string | `yuv420p` or `yuv422p10le` |
| `video.colour` | string | `"bt709"` (primaries, transfer and matrix tags) |
| `video.fit` | string | How frames were fitted to the output: `crop`, `fit` or `stretch` |
| `video.crf`, `video.preset` | int / string or null | Encoder quality and speed; `null` for ProRes |
| `source.folder` | string or null | The frame folder **relative to the sidecar's folder**, with `/` separators (`"."` when the video is inside it). `null` if no relative path exists (another drive on Windows) |
| `source.folder_name` | string | The frame folder's own name |
| `source.frame_count` | int | Frames used (unreadable files left out at analysis are not counted) |
| `source.first_frame`, `source.last_frame` | string | File names of the first and last frame, in render order |
| `source.first_taken`, `source.last_taken` | string or null | EXIF capture time of those frames, `YYYY-MM-DDTHH:MM:SS` in the camera's local time (no zone) |
| `source.order` | string or null | Frame order: `name` (natural file-name order) or `time` (EXIF capture time) |
| `source.width`, `source.height` | int | Size of the first frame, after EXIF rotation |
| `source.bit_depth` | int | `8` or `16` (the highest among the frames) |
| `source.region` | [int, int, int, int] | `[left, top, right, bottom]` of the source frame that is visible in the video, in source pixels; the whole frame for `fit` and `stretch` |
| `source.replaced_frames` | list | Frames that could not be read during the render and were replaced by the previous one: `[{"file": ..., "error": ...}]` |
| `deflicker.*` | | The curve settings: `smooth_frames`, `direction`, `monotonic`, `outliers`, `strength`, `max_ev`, `method`, `anchors` (`[[frame index, brightness], ...]`). Present when the render was started from the app or batch mode |
| `deflicker.method` | string | `gain` or `gamma` |
| `deflicker.direction_resolved` | string | The trend actually used: `down`, `up` or `none` |
| `deflicker.flicker_before`, `deflicker.flicker_after_predicted` | number | Mean absolute frame-to-frame brightness change, in 8-bit levels, before and (predicted) after correction |
| `deflicker.correction_ev_min`, `deflicker.correction_ev_max` | number | Smallest and largest per-frame correction, in stops |
| `files.brightness_csv` | string or null | Per-frame data written next to the video |
| `files.brightness_chart` | string | The chart image, when the app exported one |
| `files.frames_dir` | string or null | Folder of corrected JPEG frames, if "save frames" was on |

Brightness values are mean luma on the 0–255 scale. The per-frame values are in the CSV named by
`files.brightness_csv`.

## Example

```json
{
  "schema": "timelapse-studio/render",
  "schema_version": 1,
  "created": "2026-12-11T14:03:22+00:00",
  "app": {"name": "Timelapse Studio", "version": "0.2.0"},
  "video": {
    "file": "shoot.mp4", "codec": "h264", "width": 3840, "height": 2160,
    "fps": 29.97, "frame_rate": "30000/1001", "frames": 379, "duration_s": 12.646,
    "bit_depth": 8, "pixel_format": "yuv420p", "colour": "bt709", "fit": "crop",
    "crf": 16, "preset": "veryfast"
  },
  "source": {
    "folder": "../Copper Building/LR", "folder_name": "LR", "frame_count": 379,
    "first_frame": "DSC06844.jpg", "last_frame": "DSC07222.jpg",
    "first_taken": "2025-08-26T19:02:11", "last_taken": "2025-08-26T20:05:21",
    "order": "name", "width": 9504, "height": 5346, "bit_depth": 8,
    "region": [0, 0, 9504, 5346], "replaced_frames": []
  },
  "deflicker": {
    "smooth_frames": 120.0, "direction": "auto", "monotonic": 50.0, "outliers": 50.0,
    "strength": 100.0, "max_ev": 1.0, "method": "gain", "anchors": [],
    "direction_resolved": "down", "flicker_before": 1.18, "flicker_after_predicted": 0.054,
    "correction_ev_min": -0.31, "correction_ev_max": 0.28
  },
  "files": {"brightness_csv": "shoot_brightness.csv", "frames_dir": null,
            "brightness_chart": "shoot_brightness.png"}
}
```

The example's capture times and EV range are illustrative.
