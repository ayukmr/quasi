<img src="media/logo.png" height="150px">

Tiny handwritten Anthropic-format harness.

## Usage

Run `qsi`. Quasi defaults to the Anthropic provider, which will open a browser to authenticate.

Once set up with a provider, send a prompt...
```
┃ Refactor *all* the code in @src. Make no mistakes.
```

...or call a command:
* `/model <id>` - Switch models for the current provider.
* `/think <level>` - Set the thinking effort for the current model.
* `/provider <name>` - Switch between providers in the current session.
* `/save [name]` - Save the current session, optionally with a name.
* `/incognito` - Toggle disabling automatic session saving.
* `/yolo` - Toggle skipping confirmation prompts for dangerous tools.
* `/fast` - Toggle optimizing for tokens/sec on certain providers.
* `/zdr` - Toggle forced zero data retention on certain providers.
* `/reload` - Reload custom Lua tools.
* `/default` - Set current model as the provider default.
* `/erase` - Erase the save file for the current session.
* `/rollback` - Rollback last user prompt and model response.
* `/recache` - Refresh cache data for current provider.
* `/reauth` - Reauthenticate the current provider.

## Sessions

Sessions are automatically saved using a per-provider alternate `MINI` model, which creates a slug out of the first user message.
This behavior can be prevented by using `/incognito` to start a private chat, or by manually calling `/save` with a name.
Sessions can be resumed using `qsi -c` (last session) or `qsi <name>` (specific session).

## Providers

Quasi works with four providers:
* `anthropic`: Anthropic API using OAuth.
* `vercel`: Vercel AI Gateway API using a key.
* `openrouter`: OpenRouter API using a key.
* `boundless`: Boundless API using a key.
* `llama`: Local llama.cpp server with optional authentication.

A provider can be chosen by setting `QUASI_PROVIDER` or using `/provider`.

## Tools

Quasi comes with five built-in tools:
* `read`: Read a file, optionally with a starting offset or a line limit.
* `write`: Write a file, either creating it or overwriting it with new content.
* `edit`: Edit a file, replacing a single matched block with new text.
* `bash`: Call a read-only bash command, sandboxed using `sandbox-exec`.
* `bash_unsafe`: Call a bash command with write access.

`write`, `edit`, and `bash_unsafe` are all marked *dangerous*, which prompts to allow them to run or to give a denial reason.
Using `/yolo` automatically skips these confirmations.

Quasi can also be extended using custom Lua tools. These tools are placed in `~/.config/quasi/tools` with the `.lua` extension.
Each Lua tool needs to contain certain fields as metadata along with `call` and `render`. As an example:
```lua
name = 'greet'
description = 'Greet a user.'
params = {
    {'user', 'string', 'User to greet.'},
    {'amount', 'integer', 'Number of times to greet.'},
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

The `call` function needs to either return a string (as a single text block) or an array of content blocks:
```lua
{ type = 'text', text = '<text>' }
{ type = 'image', source = { type = 'base64', media_type = '<mime>', data = '<base64 data>' } }
{ type = 'document', source = { type = 'base64', media_type = '<mime>', data = '<base64 data>' } }
```

The `render` function will continually be called as the tool arguments stream in, so it should not have side effects.

## Configuration

Quasi uses `~/.config/quasi/provider` for provider configs, `~/.config/quasi/tools` for Lua tools, and `~/.local/state/quasi` for sessions.
