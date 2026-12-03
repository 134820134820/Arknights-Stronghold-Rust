"""Run one externally controlled match: python random_policy.py SIMCORE DATA [SEATS]."""
import json
import random
import subprocess
import sys

binary, data, *args = sys.argv[1:]
rng = random.Random(1)
with subprocess.Popen([binary, "match", "--data", data], text=True, encoding="utf-8",
                      stdin=subprocess.PIPE, stdout=subprocess.PIPE) as sim:
    def call(**request):
        sim.stdin.write(json.dumps(request) + "\n")
        sim.stdin.flush()
        reply = json.loads(sim.stdout.readline())
        if "error" in reply:
            raise ValueError(reply["error"])
        return reply

    view = call(op="reset", seed=1, tier=2, seats=int(args[0]) if args else 1)
    while not view["done"]:
        groups = {}
        for action in view["legal"]:
            groups.setdefault(action[0], []).append(action)
        action = rng.choice(rng.choice(list(groups.values())))
        view = call(op="step", id=view["decision"]["id"], action=action)
    print(json.dumps(view["result"], ensure_ascii=False))
    sim.stdin.close()
