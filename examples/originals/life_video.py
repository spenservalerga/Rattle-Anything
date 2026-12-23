"""Keeps a video of the Game of Life in few bytes, by storing only what the rules don't predict.

A video is one long list of 64-bit words: its boards one after another, each of `size` words, with
`across` words in a row.
"""

from life_words import step_words


def surprises(video: list[int], across: int, size: int) -> list[int]:
    """Each word, XORed with what the rules make of the board before. The first board has none."""
    out = []
    for i, word in enumerate(video):
        if size > 0 and i % size == 0:
            guess = step_words(video[i - size : i], across) if i > 0 else []
        out.append(word ^ (guess[i % size] if size > 0 and i >= size else 0))
    return out


def pack(video: list[int], across: int, size: int) -> bytes:
    """The video in few bytes.

    A byte below 64, say k, stands for 2**k zero words. One from 64 on, say 63 + n, has n words after it.
    """
    words = [across, size] + surprises(video, across, size)
    out = bytearray()
    i = 0
    while i < len(words):
        start = i
        if words[i] == 0:
            while i < len(words) and words[i] == 0:
                i += 1
            zeros = i - start
            while zeros > 0:
                k = zeros.bit_length() - 1
                out.append(k)
                zeros -= 1 << k
        else:
            while i < len(words) and words[i] != 0 and i - start < 192:
                i += 1
            out.append(63 + i - start)
            for word in words[start:i]:
                out += word.to_bytes(8, "little")
    return bytes(out)


def unpack(data: bytes, most: int) -> list[int] | None:
    """The video, or None for bytes that aren't one, or that hold a number or a length above `most`."""
    words = []
    at = 0
    while at < len(data):
        head = data[at]
        at += 1
        if head < 64:
            if len(words) + (1 << head) > most + 2:
                return None
            words += [0] * (1 << head)
        else:
            for _ in range(head - 63):
                if at + 8 > len(data):
                    return None
                words.append(int.from_bytes(data[at : at + 8], "little"))
                at += 8
    if len(words) < 2 or len(words) > most + 2 or words[0] > most or words[1] > most:
        return None
    across, size, rest = words[0], words[1], words[2:]
    video = []
    for i, word in enumerate(rest):
        if size > 0 and i % size == 0:
            guess = step_words(video[i - size : i], across) if i > 0 else []
        video.append(word ^ (guess[i % size] if size > 0 and i >= size else 0))
    return video


def unpack_short(data: bytes, most: int) -> list[int] | None:
    """`unpack` for a small limit: a few bytes can stand for more zeros than any machine has room for."""
    return unpack(data, most)
