# How gremLAN fits together

Any paired machine can control another. In each connection one is the **controller** and one the
**receiver**, and the receiver checks every request. A changed controller can't skip a check.

```mermaid
flowchart LR
    subgraph PC["Controller: gremlan control"]
        hooks["keyboard and mouse hooks"] --> cross["edge or hotkey crossing"]
        clip1["clipboard"]
        share1["shared folder"]
    end
    subgraph LAP["Receiver: gremlan receive"]
        gate["input gate: pinned key, capability,<br/>grant, not locked, rate limit"] --> uinput["virtual keyboard and mouse"]
        clip2["clipboard"]
        share2["shared folder host"]
    end
    cross == "Noise XX, encrypted, TCP 4250" ==> gate
    clip1 <-. "same channel, per-device permission" .-> clip2
    share1 <-. "second channel, host checks each request" .-> share2
```

Three kinds of traffic, three kinds of check:

| Traffic | Allowed by | Checked where |
|---|---|---|
| Input | capability `input`, plus a time-limited grant the receiving user gives for this connection | the receiver, on every event |
| Clipboard | `clipboard-in` / `clipboard-out`, each way separately | the machine whose clipboard it is |
| Shared folder | `folder-read` or `folder-modify`, each machine for its own folder | the machine whose folder it is |
