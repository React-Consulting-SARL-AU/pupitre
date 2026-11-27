"""Nightly sales report, mailed at 06:00."""

from dataclasses import dataclass
from datetime import date, timedelta
import os

THRESHOLD = 1_000.0


@dataclass
class Day:
    day: date
    total: float
    orders: int = 0

    def average(self) -> float:
        return self.total / self.orders if self.orders else 0.0


def last_week(rows: list[tuple[str, float, int]]) -> list[Day]:
    since = date.today() - timedelta(days=7)
    days = [Day(date.fromisoformat(d), t, n) for d, t, n in rows]
    return [d for d in days if d.day >= since]


if __name__ == "__main__":
    week = last_week([("2026-11-25", 1250.0, 31), ("2026-11-26", 840.5, 22)])
    for day in week:
        flag = "!" if day.total < THRESHOLD else " "
        print(f"{flag} {day.day:%a %d} {day.total:>9.2f} € ({day.average():.2f} avg)")
    print(os.environ.get("REPORT_TO", "owner@example.com"))
