from dataclasses import dataclass


@dataclass
class Counter:
    count: int
    step: int

    def bump(self, times: int) -> int:
        self.count += self.step * times
        return self.count

    def peek(self) -> int:
        return self.count

    @staticmethod
    def zero(step: int) -> int:
        return 0 * step
