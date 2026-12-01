# 2026-12-01 · NOC-732 · A new device asks the relay after its open request with `pairing-status` once 10 minutes passed by its own clock since the relay took it, then every second while the relay still holds it open, and at once in every new session

- Decided by: coding agent, NOC-732
- Why: RFC 0019 tells a lapse only to the devices that follow the mailbox, and the relay's clock decides when a request lapses, so the new device asks rather than guess the relay's time. An answer sent while the new device was offline is lost, so a new session asks for it.
- Instead of: a timer on the device's clock that fails `completed` by itself, or waiting for a message the relay never sends to the new device.
- Topics: sdk, pairing
