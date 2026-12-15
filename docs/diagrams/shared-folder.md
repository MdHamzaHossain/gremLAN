# Shared folders: who may do what

Each machine shares one folder (and its subfolders) and decides, per device, none, read or
modify. The machine that owns the folder checks every request.

```mermaid
sequenceDiagram
    participant A as Asker (types ls, download, upload ...)
    participant H as Host (owns the folder)
    A->>H: second encrypted connection, first message OpenFolder
    A->>H: request (a path made of checked names)
    H->>H: allowed for this device's pinned key?
    alt not allowed
        H-->>A: refused (before saying whether a folder is shared)
    else allowed
        H->>H: walk the path from the folder down, links count as not found
        H-->>A: answer or file data
        Note over H: uploads go to a hidden temp file,<br/>renamed only when complete, then logged with a version
    end
```

| Device may | Can do |
|---|---|
| nothing | nothing; every request is refused |
| read | list, download |
| modify | also upload, replace, make folders, delete |

Names are at most 255 bytes, paths 1024 bytes and 32 folders, and are checked when typed,
when sent and when received. A cut-off transfer is deleted, never resumed.
