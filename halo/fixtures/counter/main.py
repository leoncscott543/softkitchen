import time


def next_count(previous):
    current = previous + 1
    return current


count = 0
for _ in range(3):
    time.sleep(1)
    count = next_count(count)
    print(count, flush=True)
