# Product and UI design

## Composition first

Compose is the default workspace: a centered natural-language composer, starter cards when empty, a bounded conversational transcript after submission, and an accessible follow-up composer. Do not turn it into a conventional DAW or expose unnecessary engineering controls. Put advanced generation settings behind Settings. Songs remains a separate searchable library with favorites, song details and playback. Editor remains a secondary workspace with timeline, mixer, piano roll, recording and export.

## Visual consistency

Reuse shared colors and style helpers in `src/studio/panels.rs`: dark navigation and floor surfaces, subdued borders and secondary text, and cyan accent. Match current Compose styling in Songs, Editor, dialogs and settings. Avoid gratuitous redesign, extra controls, duplicated panels and visual clutter. Follow user-supplied visual references when available; preserve working controls and accessibility.

## Layout and feedback

Measure available width before placing content; constrain long text and wrap it rather than allowing horizontal overflow. Keep user messages right aligned and Musithera responses left aligned. Support minimum window sizes, long prompts, empty states, and scrolling without hiding important controls. Keep the composer compact during generation and keep cancellation visible.

Show a Musithera response with a spinner, elapsed time and actual progress stages during generation. Use engine events as the source of truth. Clearly distinguish active work, cancellation, failure and successful completion. Preserve a failed prompt for editing or retry; never present a failed stage as a success. Avoid artificial percentages or timing claims.

Use shared monitor volume across Compose and Editor, persist it as an application preference, and leave project mixing and exports unchanged. Test transitions between workspaces, busy states, playback controls and missing or invalid preferences.
