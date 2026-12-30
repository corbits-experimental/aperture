import json
import subprocess as sp
import re
import concurrent.futures as cf
from pathlib import Path

root = Path(__file__).resolve().parent
names = """pingdotgg/t3code anomalyco/rune anomalyco/opencode-rune anomalyco/opencode anthropics/claude-agent-sdk-python anthropics/anthropic-sdk-python anthropics/claude-code-action anthropics/skills anthropics/claude-code anthropics/claude-plugins-official google-gemini/gemini-cli openai/codex openai/openai-agents-python openai/openai-agents-js openai/skills openai/openai-python openai/openai-node openai/agents.md
sst/opentui badlogic/pi-mono pi-ai/pi cline/cline RooCodeInc/Roo-Code Aider-AI/aider All-Hands-AI/OpenHands OpenHands/OpenHands block/goose gooseai/goose charmbracelet/crush charmbracelet/bubbletea charmbracelet/lipgloss QwenLM/qwen-code mistralai/mistral-vibe MoonshotAI/kimi-cli Zai-org/GLM-OCR openai/swarm github/spec-kit github/copilot-cli browser-use/browser-use vercel-labs/agent-browser vercel-labs/skills vercel/ai modelcontextprotocol/python-sdk modelcontextprotocol/typescript-sdk modelcontextprotocol/inspector jlowin/fastmcp PrefectHQ/fastmcp
obra/superpowers gsd-build/get-shit-done glittercowboy/get-shit-done bmad-code-org/BMAD-METHOD garrytan/gstack affaan-m/everything-claude-code hesreallyhim/awesome-claude-code oraios/serena upstash/context7 microsoft/playwright-mcp ChromeDevTools/chrome-devtools-mcp remorses/playwriter steveyegge/beads steveyegge/gastown steipete/Peekaboo steipete/CodexBar steipete/summarize steipete/gogcli steipete/cli steipete/agent-scripts steipete/claude-code-log
openclaw/openclaw HKUDS/nanobot NousResearch/hermes-agent qwibitai/nanoclaw nanocoai/nanoclaw openai/symphony openai/shell-tool openai/whisper ast-grep/ast-grep getsentry/cli rustdesk/rustdesk BerriAI/litellm pydantic/pydantic-ai langchain-ai/deepagents CrewAIInc/crewAI fireworks-ai/fireworks mcp-use/mcp-use code-yeongyu/oh-my-opencode sst/models.dev zed-industries/agent-client-protocol agentclientprotocol/agent-client-protocol JetBrains/koog taylorotwell/laravel-agent-sdk tobi/qmd numman-ali/openskills docker/cagent openai/codex-action cursor/agent-skills openai/agentkit microsoft/markitdown astral-sh/ty supabase/cli cloudflare/agents cloudflare/vinext basecamp/omarchy DioxusLabs/dioxus ghostty-org/ghostty tailscale/tailscale""".split()


def scan(repo):
    q = """query($o:String!,$n:String!){repository(owner:$o,name:$n){nameWithOwner stargazerCount forkCount isArchived description defaultBranchRef{name target{...on Commit{oid history(first:60){totalCount nodes{oid message}}}}} pullRequests(states:MERGED){totalCount}}}"""
    o, n = repo.split("/")
    proc = sp.run(
        ["gh", "api", "graphql", "-f", "query=" + q, "-f", "o=" + o, "-f", "n=" + n],
        capture_output=True,
        text=True,
    )
    try:
        d = json.loads(proc.stdout)["data"]["repository"]
        r = d.pop("defaultBranchRef")
        h = r["target"]["history"]
        d.update(
            branch=r["name"],
            sha=r["target"]["oid"],
            commits=h["totalCount"],
            prs=d.pop("pullRequests")["totalCount"],
        )
        evidence = []
        for c in h["nodes"]:
            m = re.search(
                r"(?im)^.{0,20}(?:co-authored-by:.*(?:claude|copilot|codex|cursor|devin|gemini|opencode|aider|gpt-|noreply@anthropic)|generated (?:with|by) .{0,28}(?:claude|codex|cursor|copilot|gemini)|model: (?:gpt-|claude)|assisted-by:.*(?:claude|gpt|codex|cursor|copilot|gemini)).*$",
                c["message"],
            )
            if m:
                evidence.append([c["oid"], m[0][:200]])
        d["agent_signals"] = evidence
        return d
    except (KeyError, TypeError, ValueError, AttributeError):
        return None


if __name__ == "__main__":
    with cf.ThreadPoolExecutor(5) as ex:
        result = {d["nameWithOwner"]: d for d in ex.map(scan, names) if d}
    (root / "screen.json").write_text(json.dumps(result, indent=1))
    for n, d in sorted(result.items(), key=lambda p: -p[1]["stargazerCount"]):
        print(
            n,
            d["stargazerCount"],
            d["forkCount"],
            d["commits"],
            d["prs"],
            len(d["agent_signals"]),
        )
