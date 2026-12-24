def parse(text):
    if not text or any(not 48 <= c <= 57 for c in text):
        return None
    n = int(bytes(text))
    return n if n < 2**32 else None
