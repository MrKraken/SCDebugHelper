# sc-passphrase

Finds the game's telemetry passphrase so users don't have to copy it by hand. SC Debug Helper uses it to authenticate to the local telemetry service.

The game saves the passphrase from **Options > Comms, FOIP, VR & Head Tracking** in the player profile:

```
<channel>\USER\Client\<id>\Profiles\default\attributes.xml
    <Attr name="GameTelemetryPassphrase" value="..."/>
```

`<channel>` is the folder that holds `Bin64` (`LIVE`, `PTU`, ...). It comes from the running game's executable
(`StarCitizen.exe` or `StarCitizenDev.exe`), otherwise from the folders the caller passes in, then the default
`C:\Program Files\Roberts Space Industries\StarCitizen\{LIVE,PTU,EPTU}` installs. Detection is Windows-only.

The passphrase never leaves the PC except as the `authorization: Bearer <passphrase>` header sent to the game, and it
is never logged: `Passphrase` and `Resolved` redact it in `Debug`.

## Attribution

The profile location and attribute name are the ones the official
[StarDeck plugin](https://github.com/cig-oss/sc-stardeck-plugin) reads, which is licensed under the Star Citizen
Developer Terms and Licence. This crate is an independent implementation written from that file format, for a free,
non-commercial Star Citizen project. It is unofficial and not endorsed or supported by Cloud Imperium Games or
Roberts Space Industries.
