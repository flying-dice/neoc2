--!strict
-- `@lute/crypto`. Buffers cross to Rust as texts.
local crypto = require("@rust/lute").crypto

export type Hash<T> = { read __hash: T }
export type SecretBox = { read ciphertext: buffer, read nonce: buffer, read key: buffer }

local function hash_marker<T>(name: T): Hash<T>
	return table.freeze({ __hash = name })
end

local hashes = table.freeze({
	md5 = hash_marker("md5" :: "md5"),
	sha1 = hash_marker("sha1" :: "sha1"),
	sha256 = hash_marker("sha256" :: "sha256"),
	sha512 = hash_marker("sha512" :: "sha512"),
	blake2b256 = hash_marker("blake2b256" :: "blake2b256"),
})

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
	local name = if type(value) == "table" then value.__hash else nil
	if name == nil or (hashes :: any)[name] ~= value then
		refuse_type(value, place, caller, "hash function")
	end
	return name
end

-- As a text, which is how buffers cross to Rust.
local function text_of_buffer(value: unknown, place: number, caller: string): string
	if type(value) ~= "buffer" then
		refuse_type(value, place, caller, "buffer")
	end
	return buffer.tostring(value :: buffer)
end

-- Like Luau's own library, it takes a number for its text.
local function text_of(value: unknown, place: number, caller: string): string
	if type(value) ~= "string" and type(value) ~= "number" then
		refuse_type(value, place, caller, "string")
	end
	return tostring(value)
end

local function text_of_message(value: unknown, place: number, caller: string): string
	if type(value) == "buffer" then
		return buffer.tostring(value)
	elseif type(value) ~= "string" and type(value) ~= "number" then
		refuse_type(value, place, caller, "string or buffer")
	end
	return tostring(value)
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
		return buffer.fromstring(crypto.digest(name, text_of_message(message, 2, "digest")))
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
			local message, given_key = ...
			local text = text_of_message(message, 1, "seal")
			local key = if count == 1 then new_key() else given_key
			local ciphertext, nonce = crypto.seal(text, text_of_buffer(key, 2, "seal"))
			return table.freeze({
				ciphertext = buffer.fromstring(ciphertext),
				nonce = buffer.fromstring(nonce),
				key = key,
			})
		end :: (message: string | buffer, key: buffer?) -> SecretBox,
		open = function(...: any): buffer
			local count = select("#", ...)
			check_count(count == 1, "open", "1 argument", count)
			local box: SecretBox = ...
			-- Lute has the parts behind the one argument when it checks them.
			local ciphertext = text_of_buffer(box.ciphertext, 2, "open")
			local nonce = text_of_buffer(box.nonce, 3, "open")
			return buffer.fromstring(crypto.open(ciphertext, nonce, text_of_buffer(box.key, 4, "open")))
		end :: (box: SecretBox) -> buffer,
	}),
	password = table.freeze({
		hash = function(...: any): buffer
			local count = select("#", ...)
			check_count(count == 1, "hash", "1 arguments", count)
			return buffer.fromstring(crypto.hash_password(text_of((...), 1, "hash")))
		end :: (password: string) -> buffer,
		verify = function(...: any): boolean
			local count = select("#", ...)
			-- The name is Lute's.
			check_count(count == 2, "hash", "2 arguments", count)
			local password_hash, password = ...
			return crypto.is_password(text_of_buffer(password_hash, 1, "verify"), text_of(password, 2, "verify"))
		end :: (password_hash: buffer, password: string) -> boolean,
	}),
})
