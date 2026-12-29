import { readdirSync, readFileSync } from 'node:fs';
import { join, sep } from 'node:path';
import { fileURLToPath } from 'node:url';
import ts from 'typescript';
import { describe, expect, it } from 'vitest';

// On a Mac, Chromium gives a key that an input method takes while it puts characters together its own name, as Enter or Escape,
// and says in the event that it is composing, with the key code 229. Windows and Linux name such a key Process. A field that
// takes Enter or Escape without asking whether an input method is at work is right on Windows and wrong on a Mac alone: the
// Enter that chooses the characters sends the field, and the Escape that drops them closes it. The tests of the pages try each
// field with the keys of a Mac; this test looks through every module of the page for a field that does not ask.

// The keys that an input method takes while it puts characters together.
const TAKEN = /^(?:Enter|Escape|Tab|Backspace|Delete|Arrow(?:Up|Down|Left|Right))$/;
// The types of an input that an input method writes in. An input without a type, or with one worked out as it runs, is one too.
const WRITTEN = new Set(['text', 'search', 'number', 'email', 'url', 'tel', 'password']);
// The attributes that give an element a handler of keys.
const HANDLERS = new Set(['onKeyDown', 'onKeyDownCapture', 'onKeyUp', 'onKeyUpCapture', 'onKeyPress', 'onKeyPressCapture']);
const AND = ts.SyntaxKind.AmpersandAmpersandToken;
const OR = ts.SyntaxKind.BarBarToken;
const SAME = new Set([ts.SyntaxKind.EqualsEqualsEqualsToken, ts.SyntaxKind.EqualsEqualsToken]);
const DIFFERENT = new Set([ts.SyntaxKind.ExclamationEqualsEqualsToken, ts.SyntaxKind.ExclamationEqualsToken]);

type Handler = ts.ArrowFunction | ts.FunctionExpression | ts.FunctionDeclaration;

// The modules of the page, each with the name of its file and as it is written: every one in src but the catalogues of words.
function modulesOfThePage(): { file: string; text: string }[] {
  const source = fileURLToPath(new URL('../src', import.meta.url));
  return readdirSync(source, { recursive: true, encoding: 'utf8' })
    .filter(file => /\.tsx?$/.test(file) && !file.startsWith(`messages${sep}`))
    .map(file => ({ file, text: readFileSync(join(source, file), 'utf8') }));
}

const bare = (node: ts.Expression): ts.Expression =>
  (ts.isParenthesizedExpression(node) || ts.isAsExpression(node) || ts.isNonNullExpression(node) ? bare(node.expression) : node);

// The parts of a condition that are joined by one operator, as the tests of a && b && c are.
const operands = (node: ts.Expression, operator: ts.SyntaxKind): ts.Expression[] => {
  const expression = bare(node);
  return ts.isBinaryExpression(expression) && expression.operatorToken.kind === operator
    ? [...operands(expression.left, operator), ...operands(expression.right, operator)] : [expression];
};

const attributesOf = (element: ts.JsxOpeningLikeElement): Map<string, ts.JsxAttribute> =>
  new Map(element.attributes.properties.filter(ts.isJsxAttribute).map(attribute => [attribute.name.getText(), attribute]));

// What an attribute is given: the words of a string, or an expression. An attribute given nothing is given undefined.
function givenTo(attribute: ts.JsxAttribute | undefined): string | ts.Expression | undefined {
  const value = attribute?.initializer;
  if (value === undefined) return undefined;
  if (ts.isStringLiteral(value)) return value.text;
  if (!ts.isJsxExpression(value) || value.expression === undefined) return undefined;
  const expression = bare(value.expression);
  if (ts.isStringLiteral(expression) || ts.isNoSubstitutionTemplateLiteral(expression)) return expression.text;
  return expression.kind === ts.SyntaxKind.FalseKeyword ? 'false' : expression;
}

// Whether an input method writes in an element: a text area, an input of a type that is written in, or an element whose content
// can be edited.
function writtenIn(element: ts.JsxOpeningLikeElement): boolean {
  const attributes = attributesOf(element);
  if (attributes.has('contentEditable') && givenTo(attributes.get('contentEditable')) !== 'false') return true;
  const tag = element.tagName.getText();
  if (tag === 'textarea') return true;
  if (tag !== 'input') return false;
  const type = givenTo(attributes.get('type'));
  return typeof type !== 'string' || WRITTEN.has(type);
}

// The function that a name stands for where the name is used: one declared, or given to a constant as it is or through
// useCallback, in a block around the name or in the module.
function functionNamed(name: string, from: ts.Node): Handler | null {
  for (let node: ts.Node | undefined = from; node !== undefined; node = node.parent) {
    if (!ts.isBlock(node) && !ts.isSourceFile(node)) continue;
    for (const statement of node.statements) {
      if (ts.isFunctionDeclaration(statement) && statement.name?.text === name) return statement;
      if (!ts.isVariableStatement(statement)) continue;
      for (const declared of statement.declarationList.declarations) {
        if (!ts.isIdentifier(declared.name) || declared.name.text !== name || declared.initializer === undefined) continue;
        let given = bare(declared.initializer);
        if (ts.isCallExpression(given) && given.expression.getText() === 'useCallback' && given.arguments.length > 0) {
          given = bare(given.arguments[0]);
        }
        if (ts.isArrowFunction(given) || ts.isFunctionExpression(given)) return given;
      }
    }
  }
  return null;
}

// The function that a handler attribute is given, where it can be told: one written in the attribute, or one named there.
function handlerOf(expression: ts.Expression): Handler | null {
  const given = bare(expression);
  if (ts.isArrowFunction(given) || ts.isFunctionExpression(given)) return given;
  return ts.isIdentifier(given) ? functionNamed(given.text, given) : null;
}

// The name a handler gives the event it is handed, or null where it takes the event apart or takes none.
const eventOf = (handler: Handler): string | null => {
  const name = handler.parameters[0]?.name;
  return name !== undefined && ts.isIdentifier(name) && handler.body !== undefined ? name.text : null;
};

// The functions that a handler hands its event on to by their names, as event => keys(event) hands it to keys.
function handedOnTo(handler: Handler): Handler[] {
  const event = eventOf(handler);
  if (event === null) return [];
  const found: Handler[] = [];
  const visit = (node: ts.Node): void => {
    if (ts.isCallExpression(node) && ts.isIdentifier(node.expression) && node.arguments.some(argument => {
      const given = bare(argument);
      return ts.isIdentifier(given) && given.text === event;
    })) {
      const called = functionNamed(node.expression.text, node);
      if (called !== null && called !== handler) found.push(called);
    }
    ts.forEachChild(node, visit);
  };
  visit(handler.body!);
  return found;
}

// The places where a handler reads which key its event is of: event.key, or event.nativeEvent.key.
function keyReads(handler: Handler): ts.PropertyAccessExpression[] {
  const event = eventOf(handler);
  if (event === null) return [];
  const reads: ts.PropertyAccessExpression[] = [];
  const visit = (node: ts.Node): void => {
    if (ts.isPropertyAccessExpression(node) && node.name.text === 'key') {
      let read = bare(node.expression);
      if (ts.isPropertyAccessExpression(read) && read.name.text === 'nativeEvent') read = bare(read.expression);
      if (ts.isIdentifier(read) && read.text === event) reads.push(node);
    }
    ts.forEachChild(node, visit);
  };
  visit(handler.body!);
  return reads;
}

// Whether a read of the key can find a key that an input method takes. A read compared with names, in an equality, in the cases
// of a switch without a default or as what a list of names includes, finds one only where one of the names is one; a read used
// in any other way can find any key.
function findsAKeyOfTheInputMethod(read: ts.Expression): boolean {
  const { parent } = read;
  let names: ts.Expression[] | null = null;
  if (ts.isBinaryExpression(parent) && (SAME.has(parent.operatorToken.kind) || DIFFERENT.has(parent.operatorToken.kind))) {
    names = [parent.left === read ? parent.right : parent.left];
  } else if (ts.isSwitchStatement(parent) && parent.caseBlock.clauses.every(ts.isCaseClause)) {
    names = parent.caseBlock.clauses.map(clause => (clause as ts.CaseClause).expression);
  } else if (ts.isCallExpression(parent) && ts.isPropertyAccessExpression(parent.expression)
    && parent.expression.name.text === 'includes' && ts.isArrayLiteralExpression(bare(parent.expression.expression))) {
    names = [...(bare(parent.expression.expression) as ts.ArrayLiteralExpression).elements];
  }
  if (names === null) return true;
  return names.map(bare).some(name => !ts.isStringLiteral(name) || TAKEN.test(name.text));
}

// Whether a condition asks if an input method is putting characters together: event.nativeEvent.isComposing, the composing of
// keyOf(event), or the key code 229. A condition that asks if none is at work is the same with a ! before it, or with !== 229.
function asksIfComposing(node: ts.Expression): boolean {
  const test = bare(node);
  if (ts.isPropertyAccessExpression(test)) return test.name.text === 'isComposing' || test.name.text === 'composing';
  return ts.isBinaryExpression(test) && SAME.has(test.operatorToken.kind) && comparesTheCodeWith229(test);
}
function asksIfNotComposing(node: ts.Expression): boolean {
  const test = bare(node);
  if (ts.isPrefixUnaryExpression(test) && test.operator === ts.SyntaxKind.ExclamationToken) return asksIfComposing(test.operand);
  return ts.isBinaryExpression(test) && DIFFERENT.has(test.operatorToken.kind) && comparesTheCodeWith229(test);
}
function comparesTheCodeWith229(test: ts.BinaryExpression): boolean {
  const sides = [bare(test.left), bare(test.right)];
  return sides.some(side => ts.isPropertyAccessExpression(side) && side.name.text === 'keyCode')
    && sides.some(side => ts.isNumericLiteral(side) && side.text === '229');
}

// A statement that returns while an input method is putting characters together, as
// if (event.nativeEvent.isComposing || event.keyCode === 229) return; does.
function returnsWhileComposing(statement: ts.Statement): boolean {
  if (!ts.isIfStatement(statement) || statement.elseStatement !== undefined) return false;
  const then = statement.thenStatement;
  const returns = ts.isReturnStatement(then)
    || (ts.isBlock(then) && then.statements.length > 0 && ts.isReturnStatement(then.statements.at(-1)!));
  return returns && operands(statement.expression, OR).some(asksIfComposing);
}

// Whether a read of the key is left alone while an input method is putting characters together: it comes after a statement
// that returns then, or within that statement's own condition, or where a condition that holds only while no input method is
// at work is tested along with it or chooses the branch that holds it.
function leftToTheInputMethod(read: ts.Node, handler: Handler): boolean {
  for (let node = read; node !== handler && node.parent !== undefined; node = node.parent) {
    const { parent } = node;
    const before = ts.isBlock(parent) ? parent.statements.slice(0, parent.statements.indexOf(node as ts.Statement)) : [];
    if (before.some(returnsWhileComposing)) return true;
    if (ts.isIfStatement(parent)) {
      if (node === parent.expression && returnsWhileComposing(parent)) return true;
      if (node !== parent.elseStatement && operands(parent.expression, AND).some(asksIfNotComposing)) return true;
      if (node === parent.elseStatement && operands(parent.expression, OR).some(asksIfComposing)) return true;
    }
    if (ts.isBinaryExpression(parent) && parent.operatorToken.kind === AND) {
      let whole: ts.BinaryExpression = parent;
      while (ts.isBinaryExpression(whole.parent) && whole.parent.operatorToken.kind === AND) whole = whole.parent;
      if (operands(whole, AND).some(asksIfNotComposing)) return true;
    }
    if (ts.isConditionalExpression(parent)) {
      if (node === parent.whenTrue && operands(parent.condition, AND).some(asksIfNotComposing)) return true;
      if (node === parent.whenFalse && operands(parent.condition, OR).some(asksIfComposing)) return true;
    }
  }
  return false;
}

// The handlers of keys of the fields of a module that an input method writes in, and the places, as file:line, where one of them
// reads a key that the input method takes without leaving it to the input method.
function keysOfFields(module: ts.SourceFile): { handlers: number; taken: string[] } {
  let handlers = 0;
  const taken: string[] = [];
  const inspect = (expression: ts.Expression) => {
    handlers++;
    const handler = handlerOf(expression);
    for (const each of handler === null ? [] : [handler, ...handedOnTo(handler)]) {
      for (const read of keyReads(each)) {
        if (findsAKeyOfTheInputMethod(read) && !leftToTheInputMethod(read, each)) {
          taken.push(`${module.fileName}:${module.getLineAndCharacterOfPosition(read.getStart()).line + 1}`);
        }
      }
    }
  };
  const containsField = (node: ts.Node): boolean =>
    ((ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node)) && writtenIn(node))
    || ts.forEachChild(node, child => containsField(child) || undefined) === true;
  const visit = (node: ts.Node): void => {
    if (ts.isCallExpression(node) && ts.isPropertyAccessExpression(node.expression)
      && node.expression.name.text === 'addEventListener' && node.arguments.length >= 2
      && ts.isStringLiteral(node.arguments[0]) && node.arguments[0].text === 'keydown') {
      inspect(node.arguments[1]);
    }
    if (ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node)) {
      for (const [name, attribute] of attributesOf(node)) {
        if (!HANDLERS.has(name)) continue;
        if (!writtenIn(node) && !(ts.isJsxOpeningElement(node) && containsField(node.parent))) continue;
        const given = givenTo(attribute);
        if (given !== undefined && typeof given !== 'string') inspect(given);
      }
    }
    ts.forEachChild(node, visit);
  };
  visit(module);
  return { handlers, taken };
}

const parsed = (file: string, text: string) => ts.createSourceFile(file, text, ts.ScriptTarget.Latest, true);

describe('the fields of the page', () => {
  it('leave the keys that an input method takes to it while it puts characters together', () => {
    // Include named document/window listeners and containers of editable fields.
    const modules = modulesOfThePage().filter(({ text }) => /onKey(?:Down|Up|Press)|addEventListener/.test(text))
      .map(({ file, text }) => keysOfFields(parsed(file, text)));
    expect(modules.reduce((sum, { handlers }) => sum + handlers, 0)).toBeGreaterThan(30);
    expect(modules.flatMap(({ taken }) => taken)).toEqual([]);
  });

  it('are told apart by whether they leave those keys to the input method', () => {
    const field = (handler: string, element = '<input') => `export const Field = () => ${element} onKeyDown={${handler}} />;`;
    const taken = (text: string) => keysOfFields(parsed('Field.tsx', text)).taken;
    expect(taken("window.addEventListener('keydown', event => { if (event.key === 'Escape') close(); });")).toHaveLength(1);
    expect(taken("<section onKeyDown={e => { if (e.key === 'Enter') send(); }}><textarea /></section>")).toHaveLength(1);
    expect(taken("window.addEventListener('keydown', e => { if (e.isComposing) return; if (e.key === 'Escape') close(); });")).toEqual([]);
    expect([
      field("event => { if (event.key === 'Enter') commit(); }"),
      field("event => { if (event.key === 'Escape') cancel(); if (event.nativeEvent.isComposing) return; }"),
      field("event => { if (!event.nativeEvent.isComposing) return; if (event.key === 'Enter') commit(); }"),
      field("event => { if (event.nativeEvent.isComposing) log(); if (event.key === 'Enter') commit(); }"),
      field("event => { if (event.key === 'Enter' || !event.nativeEvent.isComposing) commit(); }"),
      field("event => { switch (event.key) { case 'Tab': next(); } }"),
      field("event => { if (['ArrowUp', 'ArrowDown'].includes(event.key)) step(); }"),
      field("event => { if (actions[event.key]) actions[event.key](); }"),
      field("event => { if (event.key === 'Enter') send(); }", '<textarea'),
      field("event => { if (event.key === 'Enter') commit(); }", '<input type={kind}'),
      field("event => { if (event.key === 'Backspace') remove(); }", '<div contentEditable'),
      `const keys = (event: KeyboardEvent) => { if (event.key === 'Escape') cancel(); }; ${field('keys')}`,
      `function keys(event: KeyboardEvent) { if (event.key === 'Escape') cancel(); } ${field('event => keys(event)')}`,
    ].map(text => taken(text).length)).toEqual([1, 1, 1, 1, 1, 1, 1, 2, 1, 1, 1, 1, 1]);
    expect([
      field("event => { if (event.nativeEvent.isComposing || event.keyCode === 229) return; if (event.key === 'Enter') commit(); }"),
      field("event => { event.stopPropagation(); if (event.nativeEvent.isComposing || event.keyCode === 229) return; if (event.key === 'Escape') cancel(); }"),
      field("event => { if (renaming === null || event.nativeEvent.isComposing) return; if (event.key === 'Enter') commit(); }"),
      field("event => { if (keyOf(event).composing) { return; } switch (event.key) { case 'Enter': commit(); } }"),
      field("event => { if (event.key === 'Enter' && !event.nativeEvent.isComposing) commit(); }"),
      field("event => { if (['ArrowUp', 'ArrowDown'].includes(event.key) && event.keyCode !== 229) step(); }"),
      field("event => { if (event.key !== 'Escape' || event.nativeEvent.isComposing) return; cancel(); }"),
      field("event => { if (event.nativeEvent.isComposing) wait(); else if (event.key === 'Enter') commit(); }"),
      field("event => { if (event.key === 'z' && event.metaKey) undo(); }"),
      field("event => { if (event.key === 'Enter') toggle(); }", '<input type="checkbox"'),
      field("event => { if (event.key === 'Enter') press(); }", '<button'),
      field('pickerKey(choose)'),
    ].flatMap(taken)).toEqual([]);
  });
});
