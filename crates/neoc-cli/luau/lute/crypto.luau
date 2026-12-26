--!strict
-- `@lute/crypto`. Buffers cross to Rust as texts.
local crypto = require("@rust/lute").crypto
local native = require("@neoc/crypto")

export type Hash<T> = { __hash: T }
export type SecretBox = { read ciphertext: buffer, read nonce: buffer, read key: buffer }

-- As in `crates/lute/src/crypto.rs`, which checks the sizes too. They are also checked here, so that errors come in the order of Lute.
local NONCE_SIZE = 24
local KEY_SIZE = 32
-- A sealed message is longer by this.
local TAG_SIZE = 16
-- Luau's own limit, `MAX_BUFFER_SIZE`.
local MAX_BUFFER_SIZE = 2 ^ 30

-- Each only says which function is meant. As in Lute it is a `userdata`, and the type is all that knows of a field. The table is not
-- frozen, as in Lute.
local hashes = {
	md5 = native.hash_of_name("md5") :: Hash<"md5">,
	sha1 = native.hash_of_name("sha1") :: Hash<"sha1">,
	sha256 = native.hash_of_name("sha256") :: Hash<"sha256">,
	sha512 = native.hash_of_name("sha512") :: Hash<"sha512">,
	blake2b256 = native.hash_of_name("blake2b256") :: Hash<"blake2b256">,
}

-- These are for a function that a script calls: an error is at the line of the script, and says what Lute says.

-- Lute counts the arguments, so that one too many is an error, and a key that is `nil` is no missing one.
local function check_count(is_right: boolean, caller: string, expected: string, count: number)
	if not is_right then
		error(`{caller}: expected {expected}, but got {count}`, 3)
	end
end

local function refuse_type(value: unknown, place: number, caller: string, expected: string): never
	error(`invalid argument #{place} to '{caller}' ({expected} expected, got {typeof(value)})`, 4)
end

local function name_of_hash(value: any, place: number, caller: string): string
	local name = native.name_of_hash(value)
	if not name then
		refuse_type(value, place, caller, "hash function")
	end
	return name
end

local function check_buffer(value: unknown, place: number, caller: string): buffer
	if type(value) ~= "buffer" then
		refuse_type(value, place, caller, "buffer")
	end
	return value :: buffer
end

-- For a nonce or a key. Lute says "open" for the key of `seal` too.
local function check_size(value: buffer, what: string, size: number)
	if buffer.len(value) ~= size then
		error(`open: {what} buffer should be {size} bytes`, 3)
	end
end

-- Lute makes the buffer for a result before it seals or opens anything. If Luau has none of this size, this is its error, without a line. A
-- size below 0 is a huge one for Lute.
local function check_size_of_result(size: number)
	if size < 0 or size > MAX_BUFFER_SIZE then
		error("memory allocation error: block too big", 0)
	end
end

-- Like Luau's own library, Lute takes a number for its text.
local function is_text(value: unknown): boolean
	return type(value) == "string" or type(value) == "number"
end

local function text_of(value: unknown, place: number, caller: string): string
	if not is_text(value) then
		refuse_type(value, place, caller, "string")
	end
	return tostring(value)
end

-- A buffer stays one, because its text is a copy.
local function check_message(value: unknown, place: number, caller: string): string | buffer
	if type(value) == "buffer" then
		return value
	elseif not is_text(value) then
		refuse_type(value, place, caller, "string or buffer")
	end
	return tostring(value)
end

local function text_of_message(message: string | buffer): string
	return if type(message) == "buffer" then buffer.tostring(message) else message
end

local function new_key(): buffer
	return buffer.fromstring(crypto.new_key())
end

return table.freeze({
	hash = hashes,
	digest = function(...: any): buffer
		local count = select("#", ...)
		check_count(count == 2, "digest", "2 arguments", count)
		local hash, message = ...
		local name = name_of_hash(hash, 1, "digest")
		return buffer.fromstring(crypto.digest(name, text_of_message(check_message(message, 2, "digest"))))
	end :: (hash: Hash<any>, message: string | buffer) -> buffer,
	secretbox = table.freeze({
		keygen = function(...: any): buffer
			local count = select("#", ...)
			check_count(count == 0, "keygen", "no arguments", count)
			return new_key()
		end :: () -> buffer,
		seal = function(...: any): SecretBox
			local count = select("#", ...)
			check_count(count == 1 or count == 2, "seal", "1 or 2 arguments", count)
			local given_message, given_key = ...
			local message = check_message(given_message, 1, "seal")
			local size = if type(message) == "buffer" then buffer.len(message) else #message
			check_size_of_result(size + TAG_SIZE)
			local key = if count == 1 then new_key() else check_buffer(given_key, 2, "seal")
			check_size(key, "key", KEY_SIZE)
			local nonce = crypto.new_nonce()
			local ciphertext = crypto.seal(text_of_message(message), nonce, buffer.tostring(key))
			return table.freeze({
				ciphertext = buffer.fromstring(ciphertext),
				nonce = buffer.fromstring(nonce),
				key = key,
			})
			-- The type of Lute's `definitions/crypto.luau`, unchanged, so that a script checks here if it does there. It allows a `nil`
			-- for the key, which is an error at run time in Lute 1.0.0 too.
		end :: (message: string | buffer, key: buffer?) -> SecretBox,
		open = function(...: any): buffer
			local count = select("#", ...)
			check_count(count == 1, "open", "1 argument", count)
			local box: SecretBox = ...
			-- Lute reads all of them before it checks the first one. Then it has them behind the one argument.
			local given_ciphertext, given_nonce, given_key = box.ciphertext, box.nonce, box.key
			local ciphertext = check_buffer(given_ciphertext, 2, "open")
			local nonce = check_buffer(given_nonce, 3, "open")
			check_size(nonce, "nonce", NONCE_SIZE)
			local key = check_buffer(given_key, 4, "open")
			check_size(key, "key", KEY_SIZE)
			check_size_of_result(buffer.len(ciphertext) - TAG_SIZE)
			return buffer.fromstring(crypto.open(buffer.tostring(ciphertext), buffer.tostring(nonce), buffer.tostring(key)))
		end :: (box: SecretBox) -> buffer,
	}),
	password = table.freeze({
		hash = function(...: any): buffer
			local count = select("#", ...)
			-- "1 arguments" is what Lute says.
			check_count(count == 1, "hash", "1 arguments", count)
			return buffer.fromstring(crypto.hash_password(text_of((...), 1, "hash")))
		end :: (password: string) -> buffer,
		verify = function(...: any): boolean
			local count = select("#", ...)
			-- The name is Lute's.
			check_count(count == 2, "hash", "2 arguments", count)
			local password_hash, password = ...
			return crypto.is_password(
				buffer.tostring(check_buffer(password_hash, 1, "verify")),
				text_of(password, 2, "verify")
			)
		end :: (password_hash: buffer, password: string) -> boolean,
	}),
})
