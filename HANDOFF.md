# Handoff

## Now
- In progress: planning a simple mode plus a full redesign. Audit: docs/AUDIT_2026-12-11.md.
- Waiting on Jon: pick a direction for simple mode. Canvas: https://claude.ai/artifact/8qF6LBbqdpnLxFqrDpJxh3
  (A one question at a time, B footage first, C fill in the tape). Claude recommends B.
  Source copies: docs/design/simple-mode/.
- Decided 2026-12-11: real accounts, signing in with the church account (Google through Supabase,
  as MSC Document Signing does; StoryVault has the code but a note says its Google setup was blocked). Volunteers get a generic "Volunteer offload"
  option, or the offload goes under the signed-in person's name.
- Confirmed 2026-12-11: simple mode is the default for everyone; team history is shared.
- Proposed, not yet confirmed: offline sign-in is remembered; volunteer offloads ask for a typed name.

## Log
- 2026-12-11: Three clickable simple-mode directions on the design canvas. B clicked through live; A and C only checked by render and logic test.
- 2026-12-11: UX audit of v0.1.21. No app code changed. NOT TESTED ON MAC.
