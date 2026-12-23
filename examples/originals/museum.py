"""Four functions that are famous for how somebody got them wrong, written the right way."""


def find(numbers: list[int], wanted: int) -> int:
    """Where `wanted` is in a sorted list, or the list's length if it isn't there."""
    low, high = 0, len(numbers)
    while low < high:
        middle = low + (high - low) // 2
        if numbers[middle] < wanted:
            low = middle + 1
        elif numbers[middle] > wanted:
            high = middle
        else:
            return middle
    return len(numbers)


def heartbeat(record: bytes) -> list[int] | None:
    """The answer to "are you there?": what was sent. Bytes 1 and 2 of the record claim how long that is."""
    if len(record) < 3:
        return None
    claimed = record[1] * 256 + record[2]
    if claimed > len(record) - 3:
        return None
    return [2, record[1], record[2], *record[3 : 3 + claimed]]


def date(days: int) -> tuple[int, int]:
    """The year, and the day of that year, of a day counted from the start of 1980."""
    year = 1980
    while days > 365:
        if year % 4 == 0 and (year % 100 != 0 or year % 400 == 0):
            if days > 366:
                days -= 366
                year += 1
            else:
                break
        else:
            days -= 365
            year += 1
    return year, days


def verify(client: int, server: int, params: int, signature: int) -> int:
    """The first error of four checks, or 0 if there was none."""
    if client != 0:
        return client
    if server != 0:
        return server
    if params != 0:
        return params
    return signature
