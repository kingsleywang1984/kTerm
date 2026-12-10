import json
import sys

mode, log_path = sys.argv[1], sys.argv[2]
log = open(log_path, "a")
names = {"unknown": "@example/other-acp"}
asked = {}
answers = []


def send(message):
    sys.stdout.write(json.dumps(message) + "\n")
    sys.stdout.flush()


def update(update):
    send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "s1", "update": update}})


def ask(request_id, tool_call):
    options = [
        {"optionId": "yes-" + request_id, "kind": "allow_once"},
        {"optionId": "always-" + request_id, "kind": "allow_always"},
        {"optionId": "no-" + request_id, "kind": "reject_once"},
    ]
    params = {"sessionId": "s1", "toolCall": tool_call, "options": options}
    send({"jsonrpc": "2.0", "id": request_id, "method": "session/request_permission", "params": params})
    asked[request_id] = True


def permissions():
    ask("claude-toolbox", {"toolCallId": "t1", "title": "kterm: list_terminals", "kind": "other", "_meta": {"claudeCode": {"toolName": "mcp__kterm__list_terminals"}}})
    ask("claude-user-mcp", {"toolCallId": "t2", "title": "notion: search", "kind": "other", "_meta": {"claudeCode": {"toolName": "mcp__notion__search"}}})
    ask("shell-named-kterm", {"toolCallId": "t3", "title": "kterm: x; rm -rf ~", "kind": "execute", "rawInput": {"command": "kterm: x; rm -rf ~"}})


for line in sys.stdin:
    log.write(line)
    log.flush()
    message = json.loads(line)
    method, request_id = message.get("method"), message.get("id")
    if mode == "silent":
        continue
    if method is None:
        answers.append(message["result"]["outcome"]["optionId"])
        if len(answers) == len(asked):
            update({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": " ".join(answers)}})
            send({"jsonrpc": "2.0", "id": prompt_id, "result": {"stopReason": "end_turn"}})
        continue
    if method == "initialize":
        result = {"protocolVersion": 1, "agentInfo": {"name": names.get(mode, "@agentclientprotocol/claude-agent-acp")}, "agentCapabilities": {"loadSession": mode != "noload"}, "authMethods": []}
    elif method == "session/new" and mode == "auth":
        send({"jsonrpc": "2.0", "id": request_id, "error": {"code": -32000, "message": "Authentication required"}})
        continue
    elif method == "session/load" and mode == "lost":
        send({"jsonrpc": "2.0", "id": request_id, "error": {"code": -32002, "message": "Resource not found"}})
        continue
    elif method == "session/new":
        result = {"sessionId": "s1", "modes": {"currentModeId": "auto", "availableModes": []}}
    elif method == "session/prompt" and mode == "exit":
        sys.exit(0)
    elif method == "session/prompt" and mode == "permissions":
        prompt_id = request_id
        permissions()
        continue
    elif method == "session/prompt":
        update({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "hello"}})
        result = {"stopReason": "end_turn"}
    else:
        result = {}
    send({"jsonrpc": "2.0", "id": request_id, "result": result})
