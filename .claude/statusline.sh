#!/bin/bash

input=$(cat)

used=$(echo "$input" | jq -r '.context_window.used_percentage // empty')
model=$(echo "$input" | jq -r '.model.display_name // "unknown"')
project_dir=$(echo "$input" | jq -r '.workspace.project_dir // empty')

# Write to project-specific file
if [ -n "$project_dir" ]; then
  mkdir -p "$project_dir/tmp"
  echo "{\"model\": \"$model\", \"context\": \"$used\"}" > "$project_dir/tmp/claude.json"
fi

# Output for Claude Code's status line (unchanged)
echo "context: ${used}% used"
