Output assets/demo.gif

Set Shell "pwsh"
Set FontFamily "Cascadia Mono"
Set FontSize 12
Set LineHeight 1.25
Set Width 920
Set Height 640
Set Padding 22
Set Margin 0
Set Framerate 24
Set PlaybackSpeed 1.0
Set TypingSpeed 14ms
Set Theme { "name": "ytfind", "black": "#0a0a0c", "red": "#ef4444", "green": "#3dd68c", "yellow": "#b09663", "blue": "#b09663", "magenta": "#c084fc", "cyan": "#67e8f9", "white": "#e4e4e7", "brightBlack": "#5b5f6e", "brightRed": "#f87171", "brightGreen": "#4ade80", "brightYellow": "#d4b483", "brightBlue": "#d4b483", "brightMagenta": "#d8b4fe", "brightCyan": "#a5f3fc", "brightWhite": "#f4f4f5", "background": "#0a0a0c", "foreground": "#e4e4e7", "selection": "#27272a", "cursor": "#3dd68c" }

Hide
Type "function prompt { '$ ' }; Clear-Host"
Enter
Sleep 400ms
Show

Sleep 300ms
Type `ytfind research "current state of fusion energy research engineering bottlenecks" "nuclear fusion progress challenges explained" --mode recent --top 1 --lang en --sample-chars 320 --keywords "magnets,SPARC" --json | jq -C '.data.finalists[0]'`
Sleep 250ms
Enter
Wait+Screen /transcript_text/
Sleep 4000ms
