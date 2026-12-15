# Product and UI design

## Direction

Use the approved Home, Chat and Editor references as the visual foundation: dark minimalist desktop music creation, not a therapy product. Home is the centered creation composer with recent activity below, Chat is the ongoing AI creation workflow, Songs is the library and Editor is the audio workstation. Keep every control tied to real functionality.

## Shared theme

`src/studio/theme.rs` defines the charcoal/violet palette, font sizes, spacing and widget defaults. Background #0D0D11; navigation #121418; surface #191A20; elevated #23242A; border #303138; accent #8959DF; primary text #F2F2F5; secondary text #A1A1AC. Selected navigation uses a restrained purple fill. Use native egui and the lightweight outlined vector icons in `src/studio/icons.rs`. Avoid gradients, unnecessary decorative animation, inconsistent colors and unrelated dependencies. Track colors distinguish audio lanes; reserve green and coral for meaningful success and error states.

## Navigation and interaction

One sidebar across workspaces: Home, Chat, Songs and Editor, followed by expandable project folders with nested chats. Open any saved chat directly. Settings and save status remain at the bottom. Home activity comes from real project, song and chat metadata; do not invent timestamps or placeholder results. Do not add navigation cards above the centered composer. Home submissions start a new chat in the active project and preserve existing chat drafts and settings. Maintain accessible labels/tooltips and responsive spacing.

Chat uses right-aligned user bubbles, left-aligned assistant feedback, avatars and timestamps when recorded. Constrain long prompts and keep the composer anchored at the bottom. Use actual progress events and support cancellation, errors, retry and saved results. The overview panel displays project/session information, generation controls and quick actions; hide it on narrow windows. Now Playing belongs at the bottom of the central workspace, after both sidebars reserve their full height. It must never extend underneath either sidebar and must resize when the right sidebar is collapsed. The Editor uses the same song player when previewing or resuming a song; its separate arrangement transport controls the mix, with no duplicate preview or volume controls. No mood tracking or clinical functionality is implied by the references. Home and Chat share a square plus button beside the prompt that opens an upward attachment menu, then a Remix, Style reference or Repaint source tray. Display full-song remix attachments above the prompt. Keep playback alive through ordinary workspace changes; only explicit transport actions or project replacement should stop it.

Editor emphasizes the timeline, compact track headers with mute/solo/volume, recognizable waveforms, purple playhead and shared transport. Arrangement, piano roll, mixer, master and optional inspector expose existing features only. Do not invent stems, MIDI clips, collaboration or unsupported controls. Preserve editing semantics, project compatibility and local generation. Keep shared monitor volume independent from the mix and exports.

## Music cards

Use the single responsive component in `src/studio/music.rs` for every music card: Chat results, Songs, Home recent songs, Editor audio library, details and Now Playing. Match the approved reference: dark restrained row, square artwork, title and duration/BPM/key, circular play/pause control, real waveform, duration/progress and ellipsis actions. On narrow panels use the same layout in two rows. Keep unknown metadata absent, label BPM and key as generation targets unless actually measured, avoid simulated waveforms, and use cached overview peaks rather than repeatedly scanning raw samples. Song Details separates original requests, actual formatted conditioning, and rendered duration; never label a repeated transformation instruction as an independently inferred style or invent acoustic measurements. Saved inactive projects use derived catalog summaries and open the owning project when acted on; never decode every project at startup.

## Verification

Check Home, all navigation routes, cross-project chat links, long names/prompts, narrow windows, empty and populated projects, generation and cancellation, playback, editing, and save/restore. A source review is not a visual or runtime test.
