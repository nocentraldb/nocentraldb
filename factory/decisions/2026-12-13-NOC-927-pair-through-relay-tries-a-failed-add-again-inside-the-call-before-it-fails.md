# 2026-12-13 · NOC-927 · `pairThroughRelay` tries a failed add again inside the call before it fails with that add's error

- Decided by: pm, 2026-12-13, on NOC-942, under the owner's standard of 2026-12-13-NOC-934-pairing-is-as-simple-for-the-user-as-possible-and-very-secure-like-a-device-code-flow.md (as simple for the user and as secure as Face ID)
- Why: Once the relay took the answer, the new device holds it, so an add that fails leaves a paired device missing from spaces. The SDK tries the add again by itself, 3 times in all, waiting 100 ms times the tries so far before the next (100 ms, then 200 ms), with no new public name; only if it still fails does the call fail with that add's error, and the app then runs `db.account.pair` with the same invitation silently, without asking the person, as 2026-12-13-NOC-938-when-something-is-off-the-app-heals-itself-with-the-sdks-help-instead-of-asking-the-user.md asks.
- Instead of: failing the call at the first failed add and leaving the retry to the app; asking the person to try again.
- Topics: sdk, pairing, rfc-0019
