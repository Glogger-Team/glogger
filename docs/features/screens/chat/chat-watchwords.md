# Chat — Watchwords

## Overview

The Watchwords tab has two peer views. **Recent alerts** is the default and shows the session's watch matches. **Configure** holds both manual and auto rule setup side by side.

## Recent alerts

- Every `watch-rule-triggered` event is appended here, newest first, for the current session; only the 50 most recent are retained. Manual and auto rules both appear; auto-generated rule hits carry an `auto` badge.
- Each row shows the rule name, channel, timestamp, sender, and the matched message. Item links inside the message are clickable and open the item.
- Clicking a row selects and highlights that exact alert. **Clear** empties the session list.
- The dashboard **Watchword Alerts** widget reads the same store. Clicking a widget row opens this tab with that specific alert selected.

Manual rules are evaluated during startup catch-up and manual scans; the ephemeral auto set is installed after game-state load, so auto matches begin with later scans and live polling.

## Configure

The two configuration areas get equal width:

- **Manual watch rules** (left): create, edit, and delete persisted rules; select a rule to preview its historical chat matches. Rules support `ContainsText`, `ContainsItemLink`, and `FromSender` conditions combined with `Any` (OR) or `All` (AND), an optional channel scope, and toast / sound / highlight notification flags.
- **Auto-watch skillbooks** (right): master toggle, **Play sound for auto alerts**, **Refresh**, future-skill picker, trained-skill block list, and dismissed-book restore. These generate ephemeral session rules for books the active character could still learn; the master toggle, sound toggle, block list, and dismissals persist.

## Storage

Manual watch rules and auto preferences persist in the app settings file, not the database. Recent alerts are session-only memory in `watchwordAlertStore`; the dashboard widget uses that same list rather than querying manual rules from the database.
