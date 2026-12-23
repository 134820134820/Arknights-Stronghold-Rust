"""Play one match with a random policy: python random_policy.py SIMCORE DATA MODE SEATS"""
import json
import random
import subprocess
import sys


def deployments(observation):
    """Every way to deploy a piece from the hand, read from the compact move masks."""
    me = observation["self"]
    hand = {piece["uid"] for piece in me["hand"] if piece}
    for piece in me["moves"]:
        if piece["uid"] in hand:
            for tile, mask in zip(me["deployMap"], piece["mask"]):
                for bit, direction in enumerate(me["directions"]):
                    if mask >> bit & 1:
                        yield ["deploy", piece["uid"], tile["row"], tile["col"], direction]


binary, data, mode, seats = sys.argv[1:]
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

    view = call(op="reset", mode=mode, seed=1, seats=int(seats))
    while not view["done"]:
        kinds = {}
        for action in [*view["legal"], *deployments(view["observation"])]:
            kinds.setdefault(action[0], []).append(action)
        action = rng.choice(rng.choice(list(kinds.values())))
        view = call(op="step", id=view["id"], action=action)
    print(json.dumps(view["result"], ensure_ascii=False))
    sim.stdin.close()
