#![no_main]

use libfuzzer_sys::fuzz_target;

use cosmic_ext_applet_avestruz::media;

fuzz_target!(|data: &[u8]| {
    // A file picked or pasted to attach to a note. A JPEG, a PNG or a
    // WebP is taken apart byte by byte to leave out what it says beside
    // the picture, and an MP4 or a QuickTime video is gone through box
    // by box to wipe what it says beside the video; and what it is is
    // told by how it starts, not by its name: so any bytes at all may
    // get there, and none may make it panic. Only what does not say
    // what it is goes by its name, which here is a video's: as one,
    // such a file is gone through as well.
    let _ = media::prepare("attached.mov".to_string(), data.to_vec());
});
