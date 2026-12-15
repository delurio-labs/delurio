# A domain that names the app's OpenAPI documents is held to them in both directions (SPEC.md §5, #8): a FastAPI-shaped
# app with four OpenAPI 3.1 documents bound to one domain split across four files, and a NestJS-shaped OpenAPI 3.0
# document. The fixture passes; each mutated copy fails with its rule, at its line. Under --no-app the documents are
# counted, not opened. A domain written out with `delurio openapi` binds back with nothing to report, the same bytes
# every time, and a changed document touches the flows that invoke its operations.
app="$TMPDIR_CASE/oa/app"
mkdir -p "$app/api/openapi" "$app/nest" "$app/graphs/bridge" "$app/graphs/tedrisat" "$app/graphs/pay"

cat > "$app/graphs/bridge/merchant.yaml" <<'EOF'
schema: delurio-graph/0
kind: domain
id: bridge
status: proposed
title: EUDI bridge
openapi:
  merchant: api/openapi/merchant.v1.json
entities:
  Payment:
    required: [id, amount, status]
    fields:
      id: { type: string }
      amount: { type: integer }
      status: { enum: [pending, paid] }
      paidAt: { type: [string, "null"], format: date-time }
      merchantSecret: { type: string, sensitivity: credential }
actions:
  create_payment:
    route: POST /v1/payments
    needs: merchantKey
    body: { type: object, required: [amount], properties: { amount: { type: integer }, reference: { type: [string, "null"] } } }
    result: { returns: Payment, status: 201 }
    refusals:
      MERCHANT_SUSPENDED: { status: 403 }
      AMOUNT_INVALID: { status: 422 }
  read_payment:
    route: GET /v1/payments/{payment_id}
    needs: merchantKey
    result: { returns: Payment }
    refusals:
      PAYMENT_UNKNOWN: { status: 404 }
      PAYMENT_ID_INVALID: { status: 422 }
EOF
cat > "$app/graphs/bridge/frontend.yaml" <<'EOF'
schema: delurio-graph/0
kind: domain
id: bridge
openapi:
  frontend: api/openapi/frontend.json
actions:
  read_session:
    route: GET /frontend/session/{session_id}
    query: { type: object, properties: { lang: { enum: [en, de, null] } } }
    result: { type: object, required: [state], properties: { state: { enum: [waiting, done] } } }
    refusals:
      SESSION_UNKNOWN: { status: 404 }
      LANG_INVALID: { status: 422 }
EOF
cat > "$app/graphs/bridge/wallet.yaml" <<'EOF'
schema: delurio-graph/0
kind: domain
id: bridge
openapi:
  wallet: api/openapi/wallet.json
actions:
  present_credential:
    route: POST /wallet/presentations
    body: { type: object, required: [vp_token], properties: { vp_token: { type: string } } }
    result: { status: 204 }
    refusals:
      PRESENTATION_INVALID: { status: 422 }
EOF
cat > "$app/graphs/bridge/admin.yaml" <<'EOF'
schema: delurio-graph/0
kind: domain
id: bridge
openapi:
  admin: api/openapi/admin.json
actions:
  suspend_merchant:
    route: POST /admin/merchants/{merchant_id}/suspension
    needs: admin
    result: { status: 204 }
  register_in_person:
    route: POST /admin/merchants/{merchant_id}/in-person
    planned: the second phase builds it
EOF

# FastAPI: no servers, operationId the function's name, Pydantic's anyOf with null, HTTPBearer, 422 on every input
cat > "$app/api/openapi/merchant.v1.json" <<'EOF'
{
  "openapi": "3.1.0",
  "info": { "title": "Bridge merchant API", "version": "1" },
  "paths": {
    "/v1/payments": {
      "post": {
        "operationId": "create_payment",
        "requestBody": { "required": true, "content": { "application/json": { "schema": { "$ref": "#/components/schemas/PaymentIn" } } } },
        "responses": {
          "201": { "description": "Created", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/PaymentOut" } } } },
          "403": { "description": "Forbidden", "content": { "application/problem+json": { "schema": { "$ref": "#/components/schemas/Problem403" } } } },
          "422": { "description": "Validation Error", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/HTTPValidationError" } } } }
        },
        "security": [{ "HTTPBearer": [] }]
      }
    },
    "/v1/payments/{payment_id}": {
      "get": {
        "operationId": "read_payment",
        "parameters": [{ "name": "payment_id", "in": "path", "required": true, "schema": { "type": "string", "title": "Payment Id" } }],
        "responses": {
          "200": { "description": "OK", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/PaymentOut" } } } },
          "404": { "description": "Not Found", "content": { "application/problem+json": { "schema": { "$ref": "#/components/schemas/Problem404" } } } },
          "422": { "description": "Validation Error", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/HTTPValidationError" } } } }
        },
        "security": [{ "HTTPBearer": [] }]
      }
    }
  },
  "components": {
    "schemas": {
      "PaymentIn": { "type": "object", "title": "PaymentIn", "required": ["amount"], "properties": { "amount": { "type": "integer", "title": "Amount" }, "reference": { "anyOf": [{ "type": "string" }, { "type": "null" }], "title": "Reference" } } },
      "PaymentOut": { "type": "object", "title": "PaymentOut", "required": ["id", "amount", "status"], "properties": { "id": { "type": "string" }, "amount": { "type": "integer" }, "status": { "type": "string", "enum": ["pending", "paid"] }, "paidAt": { "anyOf": [{ "type": "string", "format": "date-time" }, { "type": "null" }] } } },
      "Problem403": { "type": "object", "required": ["type"], "properties": { "type": { "const": "MERCHANT_SUSPENDED" }, "title": { "type": "string" } } },
      "Problem404": { "type": "object", "properties": { "type": { "type": "string", "enum": ["https://bridge.example/problems/PAYMENT_UNKNOWN"] } } },
      "HTTPValidationError": { "type": "object", "properties": { "detail": { "type": "array", "items": { "$ref": "#/components/schemas/ValidationError" } } } },
      "ValidationError": { "type": "object", "required": ["loc", "msg", "type"], "properties": { "loc": { "type": "array", "items": { "anyOf": [{ "type": "string" }, { "type": "integer" }] } }, "msg": { "type": "string" }, "type": { "type": "string" } } }
    },
    "securitySchemes": { "HTTPBearer": { "type": "http", "scheme": "bearer" } }
  }
}
EOF
cat > "$app/api/openapi/frontend.json" <<'EOF'
{
  "openapi": "3.1.0",
  "info": { "title": "Bridge frontend API", "version": "1" },
  "servers": [{ "url": "https://bridge.example/frontend" }],
  "paths": {
    "/session/{session_id}": {
      "get": {
        "operationId": "read_session",
        "parameters": [
          { "name": "session_id", "in": "path", "required": true, "schema": { "type": "string" } },
          { "name": "lang", "in": "query", "required": false, "schema": { "anyOf": [{ "enum": ["en", "de"], "type": "string" }, { "type": "null" }], "default": null } }
        ],
        "responses": {
          "200": { "description": "OK", "content": { "application/json": { "schema": { "type": "object", "required": ["state"], "properties": { "state": { "type": "string", "enum": ["waiting", "done"] } } } } } },
          "404": { "description": "Not Found" },
          "422": { "description": "Validation Error" }
        }
      }
    }
  }
}
EOF
cat > "$app/api/openapi/wallet.json" <<'EOF'
{
  "openapi": "3.1.0",
  "info": { "title": "Bridge wallet API", "version": "1" },
  "paths": {
    "/wallet/presentations": {
      "post": {
        "operationId": "present_credential",
        "requestBody": { "required": true, "content": { "application/x-www-form-urlencoded": { "schema": { "$ref": "#/components/schemas/Body_present_credential" } } } },
        "responses": { "204": { "description": "Successful Response" }, "422": { "description": "Validation Error" } }
      }
    }
  },
  "components": { "schemas": { "Body_present_credential": { "type": "object", "required": ["vp_token"], "properties": { "vp_token": { "type": "string", "title": "Vp Token" } } } } }
}
EOF
cat > "$app/api/openapi/admin.json" <<'EOF'
{
  "openapi": "3.1.0",
  "info": { "title": "Bridge admin API", "version": "1" },
  "paths": {
    "/admin/merchants/{merchant_id}/suspension": {
      "post": {
        "operationId": "suspend_merchant",
        "parameters": [{ "name": "merchant_id", "in": "path", "required": true, "schema": { "type": "string" } }],
        "responses": { "204": { "description": "Successful Response" } },
        "security": [{ "OAuth2": ["admin"] }]
      }
    }
  },
  "components": { "securitySchemes": { "OAuth2": { "type": "oauth2", "flows": { "clientCredentials": { "tokenUrl": "/token", "scopes": { "admin": "Admin" } } } } } }
}
EOF

# NestJS: OpenAPI 3.0, nullable: true, the controller's name in the operationId, the global prefix in every path
cat > "$app/graphs/tedrisat/domain.yaml" <<'EOF'
schema: delurio-graph/0
kind: domain
id: tedrisat
status: proposed
openapi:
  api: nest/tedrisat.json
entities:
  Lesson:
    required: [id, title]
    fields:
      id: { type: integer }
      title: { type: string }
      startsAt: { type: [string, "null"], format: date-time }
actions:
  createLesson:
    route: POST /api/lessons
    operationId: LessonsController_create
    needs: session
    body: { type: object, required: [title], properties: { title: { type: string }, startsAt: { type: [string, "null"], format: date-time } } }
    result: { returns: Lesson, status: 201 }
    refusals:
      TITLE_TAKEN: { status: 409 }
  listLessons:
    route: GET /api/lessons
    operationId: LessonsController_list
    needs: session
    query: { type: object, properties: { page: { type: integer } } }
EOF
cat > "$app/nest/tedrisat.json" <<'EOF'
{
  "openapi": "3.0.0",
  "info": { "title": "tedrisat", "version": "1.0" },
  "servers": [],
  "paths": {
    "/api/lessons": {
      "post": {
        "operationId": "LessonsController_create",
        "requestBody": { "required": true, "content": { "application/json": { "schema": { "$ref": "#/components/schemas/CreateLessonDto" } } } },
        "responses": { "201": { "description": "", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/LessonDto" } } } }, "409": { "description": "" } },
        "security": [{ "bearer": [] }]
      },
      "get": {
        "operationId": "LessonsController_list",
        "parameters": [{ "name": "page", "required": false, "in": "query", "schema": { "type": "integer" } }],
        "responses": { "200": { "description": "" } },
        "security": [{ "bearer": [] }]
      }
    }
  },
  "components": {
    "securitySchemes": { "bearer": { "scheme": "bearer", "bearerFormat": "JWT", "type": "http" } },
    "schemas": {
      "CreateLessonDto": { "type": "object", "properties": { "title": { "type": "string" }, "startsAt": { "type": "string", "format": "date-time", "nullable": true } }, "required": ["title"] },
      "LessonDto": { "type": "object", "properties": { "id": { "type": "integer" }, "title": { "type": "string" }, "startsAt": { "type": "string", "format": "date-time", "nullable": true } }, "required": ["id", "title"] }
    }
  }
}
EOF

cat > "$app/graphs/pay/flow.yaml" <<'EOF'
schema: delurio-graph/0
kind: flow
id: bridge.pay
status: proposed
domain: bridge
title: Read a payment
initial: reading
states:
  reading:
    invoke: { action: read_payment }
    on:
      DONE: shown
      FAIL: failed
  shown: { type: final, response: { status: 200 } }
  failed: { type: final, response: { status: 404, code: PAYMENT_UNKNOWN } }
EOF

"$DELURIO" check "$app/graphs" --strict --app "$app"
"$DELURIO" check "$app/graphs" --strict --no-app 2> "$TMPDIR_CASE/oa-no-app.txt"
cat "$TMPDIR_CASE/oa-no-app.txt"
grep -F -- '--no-app: 0 source anchors, 0 citations in words, 0 pieces of evidence and 5 OpenAPI documents name files of the application' "$TMPDIR_CASE/oa-no-app.txt"

# each mutation: the copy, the file and the sed that breaks it; the copy fails --strict with exit 2
mutate() {
  rm -rf "$TMPDIR_CASE/oa/$1"
  cp -r "$app" "$TMPDIR_CASE/oa/$1"
  sed -i "$3" "$TMPDIR_CASE/oa/$1/$2"
  code=0
  "$DELURIO" check "$TMPDIR_CASE/oa/$1/graphs" --strict --app "$TMPDIR_CASE/oa/$1" > "$TMPDIR_CASE/oa/$1.txt" || code=$?
  cat "$TMPDIR_CASE/oa/$1.txt"
  test "$code" -eq 2
}
errors() { test "$(grep -c ': error: ' "$TMPDIR_CASE/oa/$1.txt")" -eq "$2"; }

mutate unreadable graphs/bridge/wallet.yaml 's#api/openapi/wallet.json#api/openapi/wallet.v2.json#'
errors unreadable 1
grep -F 'unreadable/graphs/bridge/wallet.yaml:5:3: error: the OpenAPI document wallet, api/openapi/wallet.v2.json from the application'"'"'s repository root, is not there' "$TMPDIR_CASE/oa/unreadable.txt" | grep -F '[openapi-unreadable]'

mutate renamed graphs/bridge/merchant.yaml 's#GET /v1/payments/{payment_id}#GET /v1/payments/{id}#'
errors renamed 1
grep -F 'renamed/graphs/bridge/merchant.yaml:27:5: error: the route of read_payment, GET /v1/payments/{id}, is GET /v1/payments/{payment_id} in the document merchant: its path parameters are named otherwise' "$TMPDIR_CASE/oa/renamed.txt" | grep -F '[openapi-route]'

mutate missing graphs/bridge/frontend.yaml 's#GET /frontend/session/#GET /session/#'
grep -F 'missing/graphs/bridge/frontend.yaml:8:5: error: the route of read_session, GET /session/{session_id}, is no operation of the app'"'"'s OpenAPI documents (admin, frontend, merchant, wallet); the document frontend has the operation read_session at GET /frontend/session/{session_id}' "$TMPDIR_CASE/oa/missing.txt" | grep -F '[openapi-route]'
grep -F 'error: the OpenAPI document frontend has GET /frontend/session/{session_id} (operationId read_session), which is the route of no action of bridge' "$TMPDIR_CASE/oa/missing.txt" | grep -F '[openapi-operation-unbound]'

mutate built graphs/bridge/admin.yaml 's#    needs: admin#    needs: admin\n    planned: the second phase builds it too#'
errors built 1
grep -F 'built/graphs/bridge/admin.yaml:10:5: error: the action suspend_merchant says it is planned (the second phase builds it too), and the document admin has its operation, POST /admin/merchants/{merchant_id}/suspension: once it is built, take out planned' "$TMPDIR_CASE/oa/built.txt" | grep -F '[openapi-planned-built]'

mutate opid api/openapi/merchant.v1.json 's#"operationId": "read_payment"#"operationId": "get_payment"#'
errors opid 1
grep -F 'opid/graphs/bridge/merchant.yaml:27:5: error: the operation of read_payment, GET /v1/payments/{payment_id} of the document merchant, has the operationId get_payment, and the action'"'"'s is read_payment, its name' "$TMPDIR_CASE/oa/opid.txt" | grep -F '[openapi-operation-id]'

mutate unbound api/openapi/admin.json 's#"/admin/merchants/{merchant_id}/suspension": {#"/admin/merchants/{merchant_id}": { "delete": { "operationId": "delete_merchant", "responses": { "204": { "description": "" } } } },\n    "/admin/merchants/{merchant_id}/suspension": {#'
errors unbound 1
grep -F 'unbound/graphs/bridge/admin.yaml:5:3: error: the OpenAPI document admin has DELETE /admin/merchants/{merchant_id} (operationId delete_merchant), which is the route of no action of bridge' "$TMPDIR_CASE/oa/unbound.txt" | grep -F '[openapi-operation-unbound]'

mutate body api/openapi/merchant.v1.json 's#"amount": { "type": "integer", "title": "Amount" }#"amount": { "type": "number", "title": "Amount" }#'
errors body 1
grep -F 'body/graphs/bridge/merchant.yaml:19:5: error: create_payment and its operation, POST /v1/payments of the document merchant, differ: body.amount is integer in the graph and number in the document' "$TMPDIR_CASE/oa/body.txt" | grep -F '[openapi-schema]'

mutate query graphs/bridge/frontend.yaml 's#lang: { enum: \[en, de, null\] }#lang: { enum: [en, de] }#'
errors query 1
grep -F 'differ: query.lang may be null in the document and not in the graph' "$TMPDIR_CASE/oa/query.txt" | grep -F '[openapi-schema]'

mutate result api/openapi/merchant.v1.json 's#"id": { "type": "string" }, "amount"#"id": { "type": "string" }, "total": { "type": "integer" }, "amount"#'
errors result 2
grep -F 'differ: result.total is in the document and is no field of Payment' "$TMPDIR_CASE/oa/result.txt" | grep -F '[openapi-schema]'

mutate secret api/openapi/merchant.v1.json 's#"id": { "type": "string" }, "amount"#"id": { "type": "string" }, "merchantSecret": { "type": "string" }, "amount"#'
errors secret 2
grep -F 'secret/graphs/bridge/merchant.yaml:22:15: error: the operation of create_payment, POST /v1/payments of the document merchant, gives merchantSecret in its success response, a field of Payment with sensitivity: credential' "$TMPDIR_CASE/oa/secret.txt" | grep -F '[openapi-credential]'

# a secret marked writeOnly, as Pydantic's SecretStr is, never leaves the server
mutate writeonly api/openapi/merchant.v1.json 's#"id": { "type": "string" }, "amount"#"id": { "type": "string" }, "merchantSecret": { "type": "string", "format": "password", "writeOnly": true }, "amount"#' || true
errors writeonly 0

mutate code graphs/bridge/merchant.yaml 's#MERCHANT_SUSPENDED#MERCHANT_BLOCKED#'
errors code 2
grep -F 'code/graphs/bridge/merchant.yaml:24:27: error: the refusal MERCHANT_BLOCKED of create_payment has status 403, and the 403 response of its operation, POST /v1/payments of the document merchant, lists the codes MERCHANT_SUSPENDED, which do not include it' "$TMPDIR_CASE/oa/code.txt" | grep -F '[openapi-refusal]'
grep -F 'code/graphs/bridge/merchant.yaml:19:5: error: the 403 response of the operation of create_payment, POST /v1/payments of the document merchant, lists the code MERCHANT_SUSPENDED, and no refusal of create_payment with status 403 is it' "$TMPDIR_CASE/oa/code.txt" | grep -F '[openapi-refusal]'

mutate validation graphs/bridge/wallet.yaml '/PRESENTATION_INVALID/d; /refusals:/d'
errors validation 1
grep -F 'validation/graphs/bridge/wallet.yaml:8:5: error: the operation of present_credential, POST /wallet/presentations of the document wallet, answers 422, and no refusal of present_credential has status 422 (FastAPI gives 422 to every operation that takes input: write it as a refusal)' "$TMPDIR_CASE/oa/validation.txt" | grep -F '[openapi-refusal]'

mutate status graphs/bridge/frontend.yaml 's#SESSION_UNKNOWN: { status: 404 }#SESSION_UNKNOWN: { status: 410 }#'
errors status 2
grep -F 'status/graphs/bridge/frontend.yaml:12:26: error: the refusal SESSION_UNKNOWN of read_session has status 410, and its operation, GET /frontend/session/{session_id} of the document frontend, answers no 410 (it answers 200, 404, 422)' "$TMPDIR_CASE/oa/status.txt" | grep -F '[openapi-refusal]'

mutate needs graphs/bridge/admin.yaml '/    needs: admin/d'
errors needs 1
grep -F 'needs/graphs/bridge/admin.yaml:8:5: error: the operation of suspend_merchant, POST /admin/merchants/{merchant_id}/suspension of the document admin, requires OAuth2, and suspend_merchant needs nothing: give it needs' "$TMPDIR_CASE/oa/needs.txt" | grep -F '[openapi-security]'

mutate open api/openapi/merchant.v1.json '0,/"security": \[{ "HTTPBearer": \[\] }\]/s##"security": [{ "HTTPBearer": [] }, {}]#'
errors open 1
grep -F 'open/graphs/bridge/merchant.yaml:20:5: error: create_payment needs merchantKey, and its operation, POST /v1/payments of the document merchant, may be called with nothing' "$TMPDIR_CASE/oa/open.txt" | grep -F '[openapi-security]'

mutate nest nest/tedrisat.json 's#"startsAt": { "type": "string", "format": "date-time", "nullable": true } }, "required": \["title"\]#"startsAt": { "type": "string", "format": "date-time" } }, "required": ["title"]#'
errors nest 1
grep -F 'nest/graphs/tedrisat/domain.yaml:16:5: error: createLesson and its operation, POST /api/lessons of the document api, differ: body.startsAt may be null in the graph and not in the document' "$TMPDIR_CASE/oa/nest.txt" | grep -F '[openapi-schema]'

# the SARIF of a run lists the rules its findings are of
"$DELURIO" check "$TMPDIR_CASE/oa/code/graphs" --app "$TMPDIR_CASE/oa/code" --format sarif --output "$TMPDIR_CASE/oa/code.sarif"
grep -F '"id": "openapi-refusal"' "$TMPDIR_CASE/oa/code.sarif"

# a domain written out binds back with nothing to report, the same bytes each time
rt="$TMPDIR_CASE/oa/rt"
rm -rf "$rt"
mkdir -p "$rt/graphs"
cp -r examples/qauth-authorize "$rt/graphs/"
"$DELURIO" openapi "$rt/graphs/qauth-authorize" --output "$rt/openapi.json"
"$DELURIO" openapi "$rt/graphs/qauth-authorize" > "$rt/again.json"
cmp "$rt/openapi.json" "$rt/again.json"
grep -F '"openapi": "3.1.0"' "$rt/openapi.json"
sed -i 's/^id: qauth.authorize$/id: qauth.authorize\nopenapi: { api: openapi.json }/' "$rt/graphs/qauth-authorize/domain.yaml"
"$DELURIO" check "$rt/graphs" --strict --app "$rt" 2> "$rt/check.txt"
grep -F 'delurio check: 1 graph, 0 errors, 0 warnings; exit 0' "$rt/check.txt"
"$DELURIO" openapi "$app/graphs/bridge" --output "$rt/bridge.json"
test "$(grep -c '"operationId"' "$rt/bridge.json")" -eq 5
code=0
"$DELURIO" openapi "$TMPDIR_CASE/oa" 2> "$rt/none.txt" || code=$?
test "$code" -eq 1
grep -F 'has no domain file (kind: domain)' "$rt/none.txt"

# a changed document touches the flows that invoke the actions whose routes it has
git -C "$app" init -q
git -C "$app" -c user.name=ci -c user.email=ci@example.invalid add -A
git -C "$app" -c user.name=ci -c user.email=ci@example.invalid commit -qm fixture
sed -i 's#"title": "Payment Id"#"title": "Payment"#' "$app/api/openapi/merchant.v1.json"
(cd "$app" && "$DELURIO" affected graphs --base HEAD) > "$TMPDIR_CASE/oa/affected.txt"
cat "$TMPDIR_CASE/oa/affected.txt"
grep -F 'api/openapi/merchant.v1.json is changed: the OpenAPI document merchant of bridge, which it invokes' "$TMPDIR_CASE/oa/affected.txt"
git -C "$app" checkout -q -- .
sed -i 's#"title": "Vp Token"#"title": "Token"#' "$app/api/openapi/wallet.json"
(cd "$app" && "$DELURIO" affected graphs --base HEAD) > "$TMPDIR_CASE/oa/affected-wallet.txt"
cat "$TMPDIR_CASE/oa/affected-wallet.txt"
! grep -F 'OpenAPI document' "$TMPDIR_CASE/oa/affected-wallet.txt"
