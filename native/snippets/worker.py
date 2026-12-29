# Executed after the original Python record SDK, in one process per snippet.
import contextlib
import io
import json
import math
import sys

# A child process can bypass redirect_stdout and write to fd 1 directly.
def send(frame, *, flush):
    print("\x1eRECS\t" + frame, flush=flush)


import os
request_fd = os.environ.pop("RECS_REQUEST_FD", None)
requests = os.fdopen(int(request_fd), encoding="utf-8") if request_fd else sys.stdin
init = json.loads(requests.readline())
mode = init['mode']
code = init['code']
expression = mode in ('grep', 'eval', 'assert')
try:
    try:
        program = compile(code, '<snippet>', 'eval' if expression else 'exec')
    except SyntaxError:
        if mode != 'eval':
            raise
        expression = False
        program = compile(code, '<snippet>', 'exec')
except SyntaxError as error:
    send(json.dumps({"error": "SyntaxError: " + str(error)}), flush=True)
    sys.exit(0)


class BoundFields:
    def __getitem__(self, index):
        current = record.data_ref()
        for part in paths[index]:
            if isinstance(part, list):
                current = current[part[0]]
            else:
                current = current.get(part)
        return current

    def __setitem__(self, index, value):
        current = record.data_ref()
        for i, part in enumerate(paths[index]):
            if isinstance(part, list):
                part = part[0]
                if len(current) <= part:
                    current.extend([None] * (1 + part - len(current)))
            if i + 1 == len(paths[index]):
                current[part] = value
                break
            if part not in current if isinstance(current, dict) else current[part] is None:
                current[part] = [] if isinstance(paths[index][i+1], list) else {}
            current = current[part]


send('{}', flush=True)
for line in requests:
    q = json.loads(line)
    if 'paths' in q:
        paths = q['paths']
    record = Record(q['r'])
    outputs = []
    def emit(r):
        outputs.append(r.to_dict() if isinstance(r, Record) else r)
    env = dict(r=record,record=record,Record=Record,emit=emit,__F=BoundFields(),
               filename=q['filename'],line_num=q['line'],json=json,re=re,math=math)
    log = io.StringIO()
    try:
        with contextlib.redirect_stdout(log):
            result = eval(program, {'__builtins__': __builtins__}, env)
    except Exception as error:
        send(json.dumps({"error": type(error).__name__ + ": " + str(error)}), flush=True)
        continue
    if mode=='eval' and isinstance(result,dict):
        for k,v in result.items():
            record[k] = v
    send(json.dumps(dict(r=record.to_dict(), truth=int(bool(result)), output=outputs,
                          input=[], suppress=1, printed=log.getvalue())),flush=True)
