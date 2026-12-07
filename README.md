<img src="media/logo.png" height="150px">

Tiny handwritten Anthropic-format harness.

## Usage

Run `qsi`. Quasi defaults to its Anthropic endpoint, which will open a browser to authenticate.

Once set up with a provider, send messages or call commands:
* `/save [name]` - Save the current session, optionally with a name.
* `/model <id>` - Switch models for the current provider.
* `/think <level>` - Set the thinking effort for the current model.
* `/provider <name>` - Switch between providers in the current session.
* `/incognito` - Toggle automatic session saving.
* `/yolo` - Skip confirmation prompts for dangerous tools.
* `/reload` - Reload custom Lua tools in `~/.config/quasi/tools`.

## Sessions

Sessions are automatically saved using a per-provider alternate `MINI` model, which creates a slug out of the first user message.
This behavior can be prevented by using `/incognito` to start a private chat, or by manually calling `/save` with a name.
Sessions are saved in `~/.local/state/quasi` and can be resumed using `qsi <name>`.

## Providers

Quasi currently works with three providers:
* `anthropic`: Anthropic API using OAuth.
* `vercel`: Vercel AI Gateway API using a key.
* `llama`: Local llama.cpp server without authentication.

A provider can be chosen by setting `QUASI_PROVIDER` or using `/provider`.

## Tools

Quasi comes with 5 built-in tools:
* `read`: Read a file, optionally with a starting offset or a line limit.
* `write`: Write a file, either creating it or overwriting it with new content.
* `edit`: Edit a file, replacing a single matched block with new text.
* `bash`: Call a read-only bash command, sandboxed using `sandbox-exec`.
* `bash_unsafe`: Call a bash command with write access.

`write`, `edit`, and `bash_unsafe` are all marked *dangerous*, which prompts to allow them to run or give a denial reason.
Using `/yolo` automatically skips these confirmations.

Quasi can also be extended using Lua tools. These tools should be placed in `~/.config/quasi/tools` with the `.lua` extension.
Each Lua tool needs to contain certain fields and parameters. As an example:
```lua
name = 'greet'
description = 'Greet a user.'
params = {
    {'user', 'string', 'User to greet.'},
    {'amount', 'number', 'Number of times to greet.'},
    {'alt', 'boolean', 'Use the alternate greeting.'},
}
required = {'user'}

function call(args)
    local user = args.user
    local amount = args.amount or 1
    local alt = args.alt

    local greeting = alt and 'hi, ' or 'hello, '
    local lines = {}

    for i = 1, amount do
        lines[i] = greeting .. user
    end

    return table.concat(lines, '\n')
end

function render(args)
    local user = args.user
    local amount = args.amount or 1
    local alt = args.alt

    local suffix = alt and '*' or ''
    return 'greeted ' .. user .. suffix .. ' (' .. amount .. '×)'
end
```

The `render` function will continually be called as the tool arguments stream in, so it should not have side effects.

## Configuration

Quasi uses `~/.config/quasi` for credential files, `~/.config/quasi/tools` for Lua tools, and `~/.local/state/quasi` for sessions.

Some providers have specific setup methods:
* `anthropic`: Opens the browser to authenticate using a Claude account.
* `vercel`: Prompts to paste an AI Gateway key.
