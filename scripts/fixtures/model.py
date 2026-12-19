"""Small, deterministic GGUF for offline desktop inference, not a trained model."""
import struct
import string

ANSWER = string.ascii_uppercase + string.ascii_lowercase + string.digits


def u32(value):
    return struct.pack('<I', value)


def u64(value):
    return struct.pack('<Q', value)


def text(value):
    data = value.encode()
    return u64(len(data)) + data


def array(kind, elements):
    return u32(9) + u32(kind) + u64(len(elements)) + b''.join(elements)


def gguf():
    # One residual block. Zero attention and feed-forward weights leave the
    # current token's one-hot embedding untouched. The output row for the
    # next token wins by a wide margin, ending with EOS after the final 9.
    dim = 64
    tokens = ['<unk>', '<s>', '</s>'] + [f'<0x{i:02X}>' for i in range(256)]
    first = len(tokens)
    tokens += list(ANSWER) + ['▁']
    n = len(tokens)
    meta = {
        'general.architecture': u32(8) + text('llama'),
        'general.name': u32(8) + text('molt-fixture'),
        'tokenizer.ggml.model': u32(8) + text('llama'),
        'tokenizer.ggml.tokens': array(8, list(map(text, tokens))),
        'tokenizer.ggml.scores': array(6, [u32(0)] * n),
        'tokenizer.ggml.token_type': array(5, list(map(u32, [2, 3, 3] + [6]*256 + [1]*(n-first)))),
        'llama.attention.layer_norm_rms_epsilon': u32(6) + struct.pack('<f', 1e-5),
    }
    for key, value in {'context_length': 4096, 'embedding_length': dim, 'block_count': 1,
                       'feed_forward_length': dim, 'attention.head_count': 1,
                       'attention.head_count_kv': 1, 'rope.dimension_count': dim}.items():
        meta['llama.' + key] = u32(4) + u32(value)
    for key, value in [('bos', 1), ('eos', 2), ('unknown', 0)]:
        meta[f'tokenizer.ggml.{key}_token_id'] = u32(4) + u32(value)

    tensors = {'output_norm': ([dim], [1]*dim)}
    for name in ('attn_norm', 'ffn_norm', 'attn_q', 'attn_k', 'attn_v', 'attn_output',
                 'ffn_gate', 'ffn_down', 'ffn_up'):
        tensors['blk.0.' + name] = ([dim], [1]*dim) if 'norm' in name else ([dim, dim], [0]*dim**2)
    embedding, output = [0]*(n*dim), [0]*(n*dim)
    for token in range(n):
        column = token-first+1 if first <= token < first+len(ANSWER) else 0
        embedding[token*dim+column] = 10
    for column, token in enumerate([*range(first, first+len(ANSWER)), 2]):
        output[token*dim+column] = 10
    tensors['token_embd'] = ([dim, n], embedding)
    tensors['output'] = ([dim, n], output)

    header = b'GGUF' + u32(3) + u64(len(tensors)) + u64(len(meta))
    header += b''.join(text(k) + v for k, v in meta.items())
    weights = bytearray()
    for name, (dims, data) in tensors.items():
        header += text(name + '.weight') + u32(len(dims)) + b''.join(map(u64, dims))
        header += u32(0) + u64(len(weights))
        weights.extend(struct.pack(f'<{len(data)}f', *data))
    return header + bytes(-len(header) % 32) + weights
