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

local function text_of(message: string | buffer): string
	return if type(message) == "buffer" then buffer.tostring(message) else message
end

local function keygen(): buffer
	return buffer.fromstring(crypto.new_key())
end

return table.freeze({
	hash = hashes,
	digest = function(hash: Hash<any>, message: string | buffer): buffer
		return buffer.fromstring(crypto.digest(hash.__hash, text_of(message)))
	end,
	secretbox = table.freeze({
		keygen = keygen,
		seal = function(message: string | buffer, key: buffer?): SecretBox
			local key = if key == nil then keygen() else key
			local ciphertext, nonce = crypto.seal(text_of(message), buffer.tostring(key))
			return table.freeze({
				ciphertext = buffer.fromstring(ciphertext),
				nonce = buffer.fromstring(nonce),
				key = key,
			})
		end,
		open = function(box: SecretBox): buffer
			local ciphertext, nonce, key = box.ciphertext, box.nonce, box.key
			return buffer.fromstring(
				crypto.open(buffer.tostring(ciphertext), buffer.tostring(nonce), buffer.tostring(key))
			)
		end,
	}),
	password = table.freeze({
		hash = function(password: string): buffer
			return buffer.fromstring(crypto.hash_password(password))
		end,
		verify = function(password_hash: buffer, password: string): boolean
			return crypto.is_password(buffer.tostring(password_hash), password)
		end,
	}),
})
