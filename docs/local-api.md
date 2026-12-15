# BigThoughts Local API (v1)

## Start the listener

The desktop API is off by default. Open **Help → Settings**, check **Enable local API**,
and click **Apply**. The default port is `43781`; enter `0` to assign a free port.
Copy the endpoint and bearer token from Settings, or use **Open API documentation**.
Uncheck **Enable local API** and click **Apply** to stop the listener.

The main window remembers its Settings configuration. **Regenerate token**
invalidates the previous token. Additional windows do not start a listener
from the saved preferences; they can enable their own for the current session.

For scripted launches, `BIGTHOUGHTS_API_TOKEN` (32–256 printable ASCII characters
without spaces) opts in for the current process and overrides the saved
preferences without changing them. `BIGTHOUGHTS_API_PORT` is optional. The app
logs the URL to stderr. For example, on Linux:

```sh
export BIGTHOUGHTS_API_TOKEN="$(openssl rand -hex 32)"
./bigthoughts
```

In another shell that has the same token, or after launching the app in the
background in that shell:

```sh
BASE=http://127.0.0.1:43781
curl "$BASE/docs"
curl -H "Authorization: Bearer $BIGTHOUGHTS_API_TOKEN" "$BASE/v1/state"
```

The listener binds only to IPv4 loopback. Use `127.0.0.1`, not `localhost`, and
send `Authorization: Bearer <token>` on every `/v1/` request. `/docs` and `/`
are readable without a token. Use a native HTTP client; browser requests with
an `Origin` header and cross-origin access are not supported. Treat the token
as access to read and edit any document currently active in this window,
including any password-protected document you have unlocked. Other BigThoughts
windows opened by this instance do not inherit the listener. Enable them
separately with distinct ports and tokens if needed.

## Read and navigate

`GET /v1/state` returns `document` (null on the landing page), `page`,
`selected`, document name, save state, dark-mode state, and the available pages
with each root ID. Other calls require `document=<id>` from this response and
an explicit `page=<id>` except for document-wide search. Refresh state on HTTP
409: the active document may have changed or the editor may be busy. The
opaque document key may change on Save As. Node IDs are stored in the map and
survive renaming, moving, saving and reopening a native map; use the page ID
and node ID together. A copied node gets a new ID.

| Method and path | Query parameters (besides `document`) | Result |
| --- | --- | --- |
| `GET /v1/page` | `page` | Root and page metadata, raw map style, default palette, canvas background and same-page connection records |
| `GET /v1/node` | `page`, `id` | Node details, Markdown note, additional native fields, and style |
| `GET /v1/children` | `page`, optional `id`, `offset`, `limit` | Direct children of the node or page root |
| `GET /v1/tree` | `page`, optional `id`, `depth`, `offset`, `limit` | Flattened preorder subtree of the node or page root |
| `GET /v1/search` | `q`, optional `page`, `offset`, `limit` | Case-insensitive substring search in titles and notes; each result includes `page` and `id` |
| `POST /v1/action` | `page`, `id` where required below | Apply a UI operation; returns `ok`, `page`, and the affected `id` when applicable |

To navigate without moving the UI, read a node and follow `parent`,
`firstChild`, `nextSibling` or `previousSibling` (null at the ends). Use
`/v1/children` to list siblings under a common parent. Tree responses include
folded content, `childCount`, parent IDs, and outgoing jump links. `depth` is
relative to the requested root: `0` returns only that node; the default is 2,
and the maximum is 256. Lists use a zero-based `offset` and a default of 50,
up to 200 items per response. Reissue the request with `nextOffset` until it
is null. Re-read after edits before reusing an offset. Node JSON has a
`styleOverrides` field for explicit styling and `style` for resolved shape and
configured rules, node overrides and level values. `colors` gives computed
stroke, fill, and text colors for the page's normal, unfocused tree. `fontSize`
is in logical points; the page style can also specify a map typeface.

```sh
curl -G -H "Authorization: Bearer $BIGTHOUGHTS_API_TOKEN" \
  --data-urlencode "document=$DOC" --data-urlencode "page=$PAGE" \
  --data-urlencode 'q=meeting notes' "$BASE/v1/search"
```

## Actions

Send `Content-Type: application/json` with a fixed `Content-Length`. Actions
operate on the specified page and switch the UI to that page. Edits are
undoable and follow the editor's normal unsaved-change and autosave behavior;
the API does not save to arbitrary paths. A busy editor can reject an action.

| Action body | What `id` means |
| --- | --- |
| `{"op":"select"}` | Reveal and select the node; omit `id` to select the root |
| `{"op":"edit","patch":{"title":"New title"}}` | Node to edit |
| `{"op":"add","patch":{"title":"A child"}}` | Parent of the new last child |
| `{"op":"move","target":"other-node-id","placement":"child"}` | Branch to move; placement is `child`, `before`, or `after` |
| `{"op":"delete"}` | Non-root branch to remove, including descendants |
| `{"op":"jumpLink","target":"other-node-id","targetPage":"page-id"}` | Source node; omit `targetPage` for a same-page link, or add `"remove":true` to remove it |
| `{"op":"relation","target":"other-node-id"}` | Source of a same-page dashed connection; add `"remove":true` to remove it |
| `{"op":"style","patch":{"levels":{"1":{"shape":"diamond"}}}}` | Omit `id`; updates the page's styling |
| `{"op":"undo"}` or `{"op":"redo"}` | Omit `id`; acts on the page's undo or redo history |

Node patches accept `title` and `note` as Markdown strings, `checked` and
`folded` as booleans, `connectorNote` as a string, and `style` as an object.
Use null to clear an optional field or style override. Style keys are `shape`,
`connector`, `fill`, `stroke`, `textColor`, `fontSize`, `fontScale`, `textWidth`,
`family` (`mono` or `proportional`), `align` (`left`, `center`, `right`), and
booleans `bold`, `italic`, `underline`, `strike`, `highlight`. Use hex colors
such as `#225588`. Example shapes: `oval`, `rounded`, `square`, `diamond`,
`underline`, and `none`; example connectors: `straight`, `elbow`, `curved`,
and `dashed`. Page patches support `levels` (keyed by depth, root is `0`),
`palette` (array of colors), `canvas` (`fill`, `surface`, `accent`, `ink`,
`dark`, `pattern`), `layout` (`mode`, `direction`, `compact`, `alignLevels`,
`curve`), and `connectors` (`root`, `branch`, `callout`, `width`, `opacity`,
`color`). Patches merge keys rather than replacing the entire style.

```sh
curl "$BASE/v1/action?document=$DOC&page=$PAGE&id=$NODE" \
  -H "Authorization: Bearer $BIGTHOUGHTS_API_TOKEN" \
  -H 'Content-Type: application/json' \
  --data '{"op":"edit","patch":{"title":"Budget","style":{"fill":"#E8F2FF","bold":true}}}'
```

Use stable IDs rather than generated title fragments. Errors are JSON objects
with an `error` message. Requests are bounded to 8 KiB of headers and 128 KiB
of JSON. Responses are limited to 4 MiB; request fewer nodes when necessary.
Use an explicit port and separate tokens for separate instances. This
API does not expose the filesystem, import/export dialogs, Git, or OS actions.
