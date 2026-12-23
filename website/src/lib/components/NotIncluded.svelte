<script>
  // What NOCTURNE leaves out on purpose (docs/ROADMAP.md "Not planned for 2.0 and 1.0", COMPATIBILITY.md "What does not work, by decision").
  const no = [
    ["Transcoding", "No converting of video or sound, no remuxing and no burned-in subtitles."],
    ["Hardware transcoding", "Nothing re-encodes, so there is no graphics-card encoding to switch on."],
    ["Live TV and DVR", "No tuner support and no recordings."],
    ["Plugins", "Jellyfin plugins do not run, and the apps' plugin pages answer 404."],
    ["DLNA", "No browsing from DLNA devices and no DLNA player."],
    ["Casting", "NOCTURNE is not a cast target."],
  ];
</script>

<section id="not-included" class="section rule" aria-labelledby="not-included-h">
  <div class="wrap">
    <header class="reveal intro"><p class="kicker">Not included</p><h2 id="not-included-h" class="display-2">What it will not do.</h2>
      <p class="lede">These are choices, not gaps. If you need one of them, keep a server that has it: NOCTURNE can sit beside it as a source.</p></header>
    <div class="ledger reveal"><div class="wont"><h3>Left out on purpose</h3>
      <ul>{#each no as [t, d]}<li><strong class="text-ink">{t}.</strong> {d}</li>{/each}</ul></div>
      <div><h3>So the file has to play</h3><ul><li>A device that cannot decode a file cannot play it, and the player says so.</li><li>Re-encode that file once, or use the desktop app: it plays what mpv plays, which is nearly everything.</li><li>Image-based subtitles (PGS, VobSub) show only in players that decode them from the video.</li></ul></div></div>
  </div>
</section>
