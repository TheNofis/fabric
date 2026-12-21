"""Static text for a Foot/Neovim comparison."""

import time


def percentile(samples, ratio):
    # Берём значение из отсортированной серии без интерполяции.
    rank = max(0, round(len(samples) * ratio) - 1)
    return sorted(samples)[rank]


def summarize(routes, limit=350):
    """Проверяем задержку ответов за последние пять минут."""
    for name, samples in routes.items():
        if not samples:
            continue
        p95 = percentile(samples, 0.95)
        status = "slow" if p95 >= limit else "ok"
        yield name, status, p95


routes = {
    "/users": [132, 164, 152, 108],
    "/photos": [208, 201, 319, 481],
    "/search": [220, 280, 310, 260],
    "/settings": [95, 105, 300, 240],
}


if __name__ == "__main__":
    print("\033[?25l\033[94m~/projects/atlas\033[0m  main")
    print("❯ python monitor.py --period 5m\n")
    for minute in [15, 20, 25, 30]:
        print(f"\033[90m12:{minute}   Проверка ответов сервера\033[0m")
        for route, status, delay in summarize(routes):
            color = 32 if status == "ok" else 31
            print(f"  GET  \033[34m{route:<18}\033[0m  p95   {delay:>4} ms    \033[{color}m{status}\033[0m")
        print("  \033[33mWARN\033[0m  Время ответа превышает 350 мс\n")
    print(
        "Фотографии загружены из резервного хранилища.\n\033[36m16 запросов\033[0m   12 успешно   4 с задержкой"
    )
    time.sleep(120)
