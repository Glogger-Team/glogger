# Widget: Watchword Alerts

**ID:** `watchword-detections` | **Default size:** Medium | **Component:** `widgets/WatchwordDetectionsWidget.vue`

Compact feed of the current session's watch alerts, shared with the Watchwords tab:

- Each entry shows timestamp, rule name badge, sender, and message text. Item links in the message are clickable and open the item.
- Shows up to 15 most recent alerts from `watchwordAlertStore.recentAlerts`; newest first, capped at 50 per session.
- Clicking a row navigates to `Chat > Watchwords` and selects that exact alert in the **Recent alerts** list by its id.
- Empty state explains that alerts appear as rules fire; footer gives the session alert count.

**Data source:** `watchwordAlertStore.recentAlerts` (in-memory session history of every `watch-rule-triggered` event, including auto-generated skillbook rules).
