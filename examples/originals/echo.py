def echo(msg: bytes) -> int:
    """`ECHO 5 hello` asks for its 5 bytes back. This adds them up."""
    if msg[:5] != b"ECHO ":
        return 0
    count, space, rest = msg[5:].partition(b" ")
    if not space or not (count or b"0").isdigit():
        return 0
    return sum(rest[: int(count or b"0")])
