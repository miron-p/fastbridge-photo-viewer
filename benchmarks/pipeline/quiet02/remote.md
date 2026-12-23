# Remote browsing observations

On Windows x64, I opened the same local folder of 500 RAW copies (14.82 GB) in Bridge 2027 and the FastBridge 1.9.2 development build. There were 498 photos from one session plus two camera samples. Windows file caching stayed enabled. Bridge ran first. The comparison used each app's existing Essentials layout. The windows, grid density and mouse-wheel scaling differed. These observations are separate from the quiet runs.

## What was visible

| Interaction | Bridge | FastBridge |
|---|---|---|
| Open folder, request capture 350 ms after Return | 500 items and populated grid, about 120 tiles visible | 500 items and populated grid, 20 full tiles and first photo in Preview |
| Wheel down 1700 units | Jumped hundreds of images, grid populated while previews generated | Moved about 15 images, grid populated |
| Jump near photo 388 | Reached by wheel, thumbnails visible | Scrollbar jump showed 8 loaded tiles and placeholders before filling |
| Select 388.NEF | Metadata and selection changed. Preview pane appeared empty in the remote capture | Preview and metadata both changed. Footer reported 45 ms for embedded image |
| Reverse wheel | Populated grid | Populated grid |

The Bridge Preview pane also appeared blank in the capture after background work finished. Remote capture can omit accelerated surfaces. It cannot establish when a user at the PC saw the final preview. In FastBridge a stale selection warning remained above the loaded grid. The Bridge wheel moved much farther per gesture, making the scrollbar important in FastBridge.

## Timing limits

Measured from command submission until screenshot return, the first folder captures took 2.71 s in Bridge and 1.32 s in FastBridge. The corresponding downward wheel captures took 1.18 s and 0.42 s, with another Bridge scroll at 0.42 s after settling. These include input injection, capture and transport. They are **not application latency measurements**. Do not compute speed ratios from them.

Bridge was already open at about 1.36 GB. During the first 132 seconds after opening the folder its sampled process working set reached 2.405 GB and settled near 2.31 GB. CPU activity for Bridge fell steeply around 125 seconds after opening. The initial grid was usable much earlier. These are one-second samples for an existing process with prior work and cache history.

The manual FastBridge run used the first build with nearby prediction. The distant jump prompted the subsequent disk sweep. The manual results above describe that earlier build. Repeat locally with equal window sizes, thumbnail sizes and matching item ranges before drawing comparative conclusions.
