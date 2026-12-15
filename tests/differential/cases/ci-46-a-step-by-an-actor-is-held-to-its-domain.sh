# A step's by names a kind or an actor of its flow's domain, a step by an actor calls only what a policy for it lists,
# and a domain that gives actors names each policy's actor among them (SPEC.md §5, Actors; d-1215-36)
"$DELURIO" check examples/payment-bridge --strict
cp -r examples/payment-bridge "$TMPDIR_CASE/actors"
sed -i 's/^    by: wallet$/    by: walet/' "$TMPDIR_CASE/actors/pay/flow.yaml"
sed -i 's/do: \[createRequest, readResult, cancelRequest\]/do: [createRequest, readResult]/' "$TMPDIR_CASE/actors/domain/domain.yaml"
sed -i 's/^  - { actor: wallet, do: \[postPresentation\] }$/&\n  - { actor: bank, do: [postPresentation] }/' "$TMPDIR_CASE/actors/domain/wallet.yaml"
code=0
"$DELURIO" check "$TMPDIR_CASE/actors" --strict > "$TMPDIR_CASE/actors.txt" 2>&1 || code=$?
cat "$TMPDIR_CASE/actors.txt"
test "$code" -eq 2
grep -F 'actors/pay/flow.yaml:33:5: error: state awaitingWallet is by walet, which is neither human, ai, agent nor ci, nor an actor of the domain example.bridge' "$TMPDIR_CASE/actors.txt" | grep -F '[actor-unknown]'
grep -F 'actors/pay/flow.yaml:36:37: error: CANCEL from awaitingWallet is by merchantBackend, and it leads to cancelling, which calls cancelRequest; no policy for merchantBackend in the domain example.bridge lists cancelRequest in do' "$TMPDIR_CASE/actors.txt" | grep -F '[actor-not-allowed]'
grep -F 'actors/domain/wallet.yaml:10:7: error: a policy is for bank, which is not an actor of the domain example.bridge' "$TMPDIR_CASE/actors.txt" | grep -F '[policy-unknown]'
grep -F 'delurio check: 1 graph, 3 errors, 0 warnings; exit 2' "$TMPDIR_CASE/actors.txt"
"$DELURIO" check "$TMPDIR_CASE/actors" --format sarif --output "$TMPDIR_CASE/actors.sarif"
node -e '
  const run = JSON.parse(require("fs").readFileSync(process.argv[1], "utf8")).runs[0];
  const level = Object.fromEntries(run.tool.driver.rules.map((r) => [r.id, r.defaultConfiguration.level]));
  for (const id of ["actor-unknown", "actor-not-allowed", "policy-unknown"]) if (level[id] !== "error") throw new Error(`${id} is ${level[id]}, not error`);
  const where = run.results.map((r) => `${r.ruleId} ${r.locations[0].physicalLocation.region.startLine} ${r.locations[0].logicalLocations[0].fullyQualifiedName}`);
  for (const w of ["actor-unknown 33 example.pay/states/awaitingWallet", "actor-not-allowed 36 example.pay/states/awaitingWallet/on/CANCEL", "policy-unknown 10 example.bridge/policies/bank/actor"]) if (!where.includes(w)) throw new Error(`no ${w} in ${where.join("; ")}`);
' "$TMPDIR_CASE/actors.sarif"
# the page draws a step by an actor of kind system in a box of its own, with the actor's title, and names the systems
"$DELURIO" page examples/payment-bridge/pay --out "$TMPDIR_CASE/actors-page"
grep -F 'class="node node-server by-system" data-state="awaitingWallet"' "$TMPDIR_CASE/actors-page/index.html"
grep -F "awaitingWallet · the person's wallet app" "$TMPDIR_CASE/actors-page/index.html"
grep -F "another system does it: the merchant" "$TMPDIR_CASE/actors-page/index.html"
