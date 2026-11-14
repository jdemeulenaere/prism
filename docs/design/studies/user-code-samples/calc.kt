// A calculator: a recursive-descent parser builds a tree of data classes, an evaluator
// walks it with variables and built-in functions, and errors are exceptions caught per line.
package samples.calc

import kotlin.math.pow
import kotlin.math.sqrt

// The syntax tree: one data class per kind of expression.
sealed interface Expr {
    data class Num(val value: Double) : Expr
    data class Var(val name: String) : Expr
    data class Neg(val operand: Expr) : Expr
    data class Binary(val op: Char, val left: Expr, val right: Expr) : Expr
    data class Call(val function: String, val args: List<Expr>) : Expr
}

class ParseException(message: String, val position: Int) : Exception(message)

class EvalException(message: String) : Exception(message)

// A recursive-descent parser over the characters of `source`.
class Parser(private val source: String) {
    private var pos = 0

    fun parse(): Expr {
        val expr = expression()
        skipSpaces()
        if (pos < source.length) throw ParseException("Unexpected '${source[pos]}'", pos)
        return expr
    }

    // expression := term (('+' | '-') term)*
    private fun expression(): Expr {
        var left = term()
        while (true) {
            left = when {
                match('+') -> Expr.Binary('+', left, term())
                match('-') -> Expr.Binary('-', left, term())
                else -> return left
            }
        }
    }

    // term := factor (('*' | '/') factor)*
    private fun term(): Expr {
        var left = factor()
        while (true) {
            left = when {
                match('*') -> Expr.Binary('*', left, factor())
                match('/') -> Expr.Binary('/', left, factor())
                else -> return left
            }
        }
    }

    // factor := '-' factor | primary ('^' factor)?
    private fun factor(): Expr {
        if (match('-')) return Expr.Neg(factor())
        val base = primary()
        return if (match('^')) Expr.Binary('^', base, factor()) else base
    }

    // primary := number | name | name '(' arguments ')' | '(' expression ')'
    private fun primary(): Expr {
        skipSpaces()
        val start = pos
        val c = peek() ?: throw ParseException("Unexpected end of input", pos)
        return when {
            c == '(' -> {
                pos++
                val inner = expression()
                expect(')')
                inner
            }
            c.isDigit() || c == '.' -> {
                while (peek()?.isDigit() == true || peek() == '.') pos++
                val text = source.substring(start, pos)
                val value = text.toDoubleOrNull()
                    ?: throw ParseException("Invalid number '$text'", start)
                Expr.Num(value)
            }
            c.isLetter() -> {
                while (peek()?.isLetterOrDigit() == true) pos++
                val name = source.substring(start, pos)
                if (match('(')) Expr.Call(name, arguments()) else Expr.Var(name)
            }
            else -> throw ParseException("Unexpected '$c'", pos)
        }
    }

    private fun arguments(): List<Expr> {
        val args = mutableListOf<Expr>()
        if (match(')')) return args
        do {
            args.add(expression())
        } while (match(','))
        expect(')')
        return args
    }

    private fun peek(): Char? = source.getOrNull(pos)

    private fun match(c: Char): Boolean {
        skipSpaces()
        if (peek() != c) return false
        pos++
        return true
    }

    private fun expect(c: Char) {
        if (!match(c)) throw ParseException("Expected '$c'", pos)
    }

    private fun skipSpaces() {
        while (peek()?.isWhitespace() == true) pos++
    }
}

private val functions: Map<String, (List<Double>) -> Double> = mapOf(
    "sqrt" to { args -> sqrt(args.first()) },
    "min" to { args -> args.min() },
    "max" to { args -> args.max() },
    "avg" to { args -> args.sum() / args.size },
)

fun evaluate(expr: Expr, variables: Map<String, Double>): Double = when (expr) {
    is Expr.Num -> expr.value
    is Expr.Var -> variables[expr.name] ?: throw EvalException("Unknown variable '${expr.name}'")
    is Expr.Neg -> -evaluate(expr.operand, variables)
    is Expr.Binary -> {
        val left = evaluate(expr.left, variables)
        val right = evaluate(expr.right, variables)
        when (expr.op) {
            '+' -> left + right
            '-' -> left - right
            '*' -> left * right
            '/' -> if (right == 0.0) throw EvalException("Division by zero") else left / right
            '^' -> left.pow(right)
            else -> throw EvalException("Unknown operator '${expr.op}'")
        }
    }
    is Expr.Call -> {
        val function = functions[expr.function]
            ?: throw EvalException("Unknown function '${expr.function}'")
        val args = expr.args.map { evaluate(it, variables) }
        try {
            function(args)
        } catch (e: NoSuchElementException) {
            throw EvalException("'${expr.function}' needs an argument")
        }
    }
}

// The names of the variables an expression reads.
fun variablesOf(expr: Expr): Set<String> = when (expr) {
    is Expr.Num -> emptySet()
    is Expr.Var -> setOf(expr.name)
    is Expr.Neg -> variablesOf(expr.operand)
    is Expr.Binary -> variablesOf(expr.left) + variablesOf(expr.right)
    is Expr.Call -> expr.args.flatMap { variablesOf(it) }.toSet()
}

// Runs one line: `name = expression` defines a variable, anything else is only evaluated.
fun run(line: String, variables: MutableMap<String, Double>): String {
    val name = line.substringBefore('=', missingDelimiterValue = "").trim()
    val source = if (name.isEmpty()) line else line.substringAfter('=')
    return try {
        val expr = Parser(source).parse()
        val value = evaluate(expr, variables)
        if (name.isEmpty()) {
            "$value"
        } else {
            variables[name] = value
            val inputs = variablesOf(expr).sorted().joinToString().ifEmpty { "constants" }
            "$name = $value (from $inputs)"
        }
    } catch (e: ParseException) {
        "parse error at ${e.position}: ${e.message}"
    } catch (e: EvalException) {
        "error: ${e.message}"
    }
}

fun main() {
    val variables = mutableMapOf("pi" to 3.141592653589793)
    val lines = listOf(
        "radius = 2",
        "area = pi * radius ^ 2",
        "max(area, 10) / (1 + 1)",
        "sqrt(16) + -3 * (2 - 5)",
        "2 * (3 + ",
        "height * 2",
        "1 / (radius - 2)",
        "min()",
    )
    for (line in lines) {
        println("$line  =>  ${run(line, variables)}")
    }
    println("defined: ${variables.keys.sorted().joinToString()}")
}
