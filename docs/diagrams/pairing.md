# Pairing: how two machines learn to trust each other

Pairing alone allows nothing. It only makes each side remember the other's key. What each side
allows is chosen separately, at the end.

```mermaid
sequenceDiagram
    participant L as One machine (gremlan pair --listen)
    participant P as The other (gremlan pair ADDRESS)
    P->>L: connect
    L-->>P: Noise XX handshake (each proves its key)
    Note over L,P: both derive the same 6-digit code from the handshake
    L->>L: user compares the code on both screens
    P->>P: user compares the code on both screens
    Note over L,P: both must say yes, or nothing is saved
    L->>L: choose what the other may do here: input, clipboard, folder
    P->>P: choose what the other may do here: input, clipboard, folder
    L-->>P: both save the other's key, owner-only file
```

Afterwards a device is known only by the key its handshake proved. A device with any other key
is refused, and the connecting machine checks the other's key before revealing its own.
