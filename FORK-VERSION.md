# Fork version tracking

| Fork release | Upstream base        | Notes                                                                                                                                                                                                                   |
| ------------ | -------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| v0.10.4      | cjpais/Handy v0.10.3 | Semver workaround for the four-part fork-patch convention. The app and updater report 0.10.4; the Windows MSI ProductVersion is 0.10.4. The fork code is based on upstream tag v0.10.3 plus the fork's remote-STT work. |
| v0.10.5      | cjpais/Handy v0.10.3 | Remote-STT language selector and per-retry language override. The app and updater report 0.10.5; the Windows MSI ProductVersion is 0.10.5.                                                                              |

When upstream releases a new base, record it here before building the next fork release.
