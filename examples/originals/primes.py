"""How many primes there are up to a number, counted in the plainest way."""


def count_primes(n: int) -> int:
    """2, 3, 5, 7 and 11 are the primes up to 12, so count_primes(12) is 5."""
    if n > 10_000:
        raise ValueError("this would take too long")
    count = 0
    for number in range(2, n + 1):
        divisor = 2
        while number % divisor != 0:
            divisor += 1
        if divisor == number:
            count += 1
    return count
