#!/usr/bin/python3
"""Mede snapshots completos do Clodagy Mobile por HTTP no computador local."""

import argparse
import json
import math
from pathlib import Path
import statistics
import tempfile
import time

from linux_metrics import clock, counters
from measure_stability import save_report
from validate_mobile import BOARD_SECRET, Mobile, ROOT


class LargePanel(Mobile):
    def seed_workspace(self):
        super().seed_workspace()
        data = json.loads(self.cfg.read_bytes())
        sessions = data["projects"][0]["sessions"]
        # Seven tasks (including room 10) already exist in the mobile fixture.
        for task in range(11, 724):
            meta = dict(name=f"Tarefa {task}", agent="codex", tool="Codex CLI")
            if task <= 137:
                meta["team_chat"] = dict(team=data["teams"][0], coordinator="codex")
            sessions[str(task)] = meta
        data["next"] = 724
        sessions["1"]["chat"]["messages"] = [
            dict(
                author="Codex CLI",
                text=f"{i:02} " + "x" * 15997,
                sent_at=1700000000 + i,
            )
            for i in range(60)
        ]
        self.cfg.write_text(json.dumps(data), encoding="utf-8")

    def measure(self):
        payload = dict(op="snapshot", task=1, teams=True, team="room:10")
        for _ in range(5):
            data = self.post(payload)
        if BOARD_SECRET in json.dumps(data, ensure_ascii=False) or str(
            self.home
        ) in str(data):
            raise AssertionError("Informação local no snapshot móvel.")
        latencies = []
        ticks = counters(self.app.pid)[2]
        for _ in range(self.options.samples):
            started = time.monotonic()
            data = self.post(payload)
            latencies.append((time.monotonic() - started) * 1000)
            if (
                len(data["tasks"]) != 720
                or len(data["teams"]) != 64
                or data["team"]["id"] != "room:10"
                or len(data["detail"]["messages"]) != 60
                or len(data["detail"]["messages"][-1]["text"]) != 16000
            ):
                raise AssertionError("Dados incompletos na resposta móvel.")
        ticks = counters(self.app.pid)[2] - ticks
        latencies.sort()
        return dict(
            samples=len(latencies),
            tasks=720,
            rooms=128,
            summaries=64,
            messages=60,
            message_bytes=16000,
            p50_ms=round(statistics.median(latencies), 2),
            p95_ms=round(latencies[math.ceil(len(latencies) * 0.95) - 1], 2),
            process_cpu_ms=round(1000 * ticks / clock),
        )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/clodagy")
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--samples", type=int, default=100)
    parser.set_defaults(delegation=None)
    options = parser.parse_args()
    if options.samples < 1:
        parser.error("É preciso medir ao menos uma resposta.")
    options.binary = options.binary.resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="clodagy-panel-") as home:
        with LargePanel(Path(home), options) as gui:
            result = gui.measure()
    save_report(options.out, result)
    print(json.dumps(result))


if __name__ == "__main__":
    main()
