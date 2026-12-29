import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import ts from 'typescript';
import { expect, it } from 'vitest';

it('provides a cancellation path for every direct JSX drag in the studio', () => {
  const root = fileURLToPath(new URL('../src/studio/', import.meta.url));
  const missing: string[] = [];
  for (const file of readdirSync(root, { recursive: true, encoding: 'utf8' }).filter(name => name.endsWith('.tsx'))) {
    const source = ts.createSourceFile(file, readFileSync(join(root, file), 'utf8'), ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
    function visit(node: ts.Node) {
      if (ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node)) {
        const names = new Set(node.attributes.properties.filter(ts.isJsxAttribute).map(attr => attr.name.getText(source)));
        if (names.has('onPointerDown') && names.has('onPointerMove') && !names.has('onPointerCancel') && !names.has('onLostPointerCapture')) {
          missing.push(file + ':' + (source.getLineAndCharacterOfPosition(node.getStart(source)).line + 1));
        }
      }
      ts.forEachChild(node, visit);
    }
    visit(source);
  }
  expect(missing).toEqual([]);
});
