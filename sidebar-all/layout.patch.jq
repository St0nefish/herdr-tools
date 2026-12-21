# Turns a cloned layout (main, or main-bg) into the all-in-one one: the `sidebar-lists` column's two blocks (spaces:
# sheet-side part=spaces, and agents: sheet-side part=agents or agents-bg) become one block running `sidebar-all`.
# The sidebar's top and foot blocks and everything else stay as they are.
#   jq -f sidebar-all/layout.patch.jq ~/.config/herdr-app/layouts/main-bg.json > ~/.config/herdr-app/layouts/main-all.json
# Fails (exit 5) instead of writing a layout when the column is missing or does not hold exactly the two list blocks.
def lists: {id: "lists", type: "block", content: {mod: "sidebar-all"}, size: {weight: 1}, min: 90};
if ([.. | objects | select(.id == "sidebar-lists")] | length) != 1 then error("layout has no single sidebar-lists column")
else walk(
  if type == "object" and .id == "sidebar-lists" then
    (if (.children | map(.id) | sort) == ["agents", "spaces"] then .children = [lists] else error("sidebar-lists does not hold the spaces and agents blocks") end)
  else . end)
end
