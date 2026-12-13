# Desktop interface standard

Use this standard for every new or changed view. The first screen should make the current state, the next useful action and its scope clear. A layout fails review if expanding a window leaves a narrow operational column surrounded by unused space, if shrinking it hides a control, or if reading a row requires scanning across unrelated content.

## Choose a layout by task

| Task | With room | When space runs out |
| --- | --- | --- |
| Monitor and act, as in Home | A single summary strip links to real data. Stack recent meetings below tools and devices below tasks in independently sized columns. | Stack sections in reading order. Keep one page scroll and a way to the full list. |
| Manage services, as in AI apps | Keep primary controls together. Place status, connected devices and recent activity alongside. | Move secondary sections below the controls. Keep labels with their values. |
| Browse and inspect, as in Devices and Meetings | Keep the list and selected detail visible together. Let long panes scroll. | Give detail the space it needs and preserve a keyboard route back to the list. |
| Configure, as in Awake and Settings | Group related rows under short headings. Align actions at the end of each row. | Stack groups. Wrap explanations before shrinking controls. |
| Read or edit a document | Constrain the text measure inside the workspace. Leave space for supporting material such as the transcript. | Keep text legible and give secondary material a separate entry point. |

## Shared frame

- Start with the module header and shared frame in [modules.ts](../../src/app/modules.ts) and [style.css](../../src/ui/style.css). Align the title, sections and main action. Use one primary action. Put less common choices near what they affect.
- Use the available width inside `main`. Share `--page-gutter`, `--workspace-gap` and `--workspace-section-gap`. Use `--reading-width` for continuous text. Use flexible tracks such as `minmax(0, 1fr)`. Base layout changes on the space left after resizing the sidebar. Keep a usable base layout without container queries.
- Let `main` scroll by default. Reserve `data-view-wide` for workspaces that manage their own height. Give each scrolling pane a shrinkable parent and one clear scroll owner. Keep the sidebar fixed.
- Reuse [UI components](../../src/ui/ui.ts), typography, theme colors and hairlines. Reserve blue for actions and selection, amber for attention and red for errors or destructive actions. Include a label or icon with status. Avoid decorative panels and repeated borders.

## Interaction and data

- Keep the hit areas for selecting, navigating and changing state distinct. Name icon controls, preserve visible keyboard focus and restore it when an item closes or disappears.
- Show immediate feedback on a slow action. Use shared fades, collapses and reduced motion behavior. Reserve timer space and keep rows stable during updates. Update live values in place without fading a row to zero. Preserve keyboard focus and the reading position while new entries arrive.
- Give shortcuts a visible cue before hover. Use an outlined action for a command or a trailing chevron for a row that opens another view. Keep inline links underlined. A single-action row has one keyboard target.
- Use the same permissions and data source as the destination. Show loading, empty, offline, denied and locked states explicitly. Clear sensitive content on lock. Keep sample values in the browser preview.
- Put English and Spanish strings together in [messages.ts](../../src/i18n/messages.ts). Use [time.ts](../../src/ui/time.ts) for dates, durations and timestamps.

## Review before merging

1. Inspect 1040 × 640, a typical laptop and a wide desktop around 2100 × 1050. Drag the sidebar and try the collapsed rail. Check the last row, long names, scroll, focus and overlays.
2. Check English and Spanish, both themes and reduced motion. Use the keyboard to reach the main action, open detail and return. Confirm no focus lands in hidden content.
3. Exercise a real state change and verify the related summary or list updates. Try an empty state and a relevant failure or permission boundary. Identify any preview-only data when reporting results.
4. Run `npm run check`, `npm run test:web` and the production build. Run the meeting privacy check when changing surfaces that display meeting content.
