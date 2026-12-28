// Read-only comparison of the ARM and x86 codec against the same GGPK bundle.
#include <CommonCrypto/CommonDigest.h>
#include <algorithm>
#include <cstdint>
#include <cstdio>
#include <fstream>
#include <stdexcept>
#include <string>
#include <vector>
extern "C" int Ooz_Decompress(const uint8_t*, uint32_t, uint8_t*, size_t);

static uint64_t le(const uint8_t* p, unsigned n) {
    uint64_t v = 0;
    for (unsigned i=0; i<n; ++i) v |= uint64_t(p[i]) << (8*i);
    return v;
}
static std::vector<uint8_t> read_at(std::ifstream& f, uint64_t offset, size_t n) {
    if(n > 32*1024*1024) throw std::runtime_error("read too large");
    std::vector<uint8_t> buf(n+64);
    f.seekg(offset);
    if (!f.read(reinterpret_cast<char*>(buf.data()), n)) throw std::runtime_error("short read");
    return buf;
}
int main(int argc, char** argv) {
    try {
        if(argc != 5) throw std::runtime_error("usage: verify_bundle archive offset length chunk-limit (0=all)");
        std::ifstream f(argv[1], std::ios::binary);
        const uint64_t start=std::stoull(argv[2]), length=std::stoull(argv[3]);
        const unsigned limit=std::stoul(argv[4]);
        if(!f) throw std::runtime_error("cannot open archive");
        auto h=read_at(f,start,60);
        uint64_t pos=12+le(h.data()+8,4), total=le(h.data()+20,8);
        unsigned count=le(h.data()+36,4), chunk=le(h.data()+40,4);
        if(chunk==0 || chunk>16*1024*1024 || count!=(total+chunk-1)/chunk
           || 60+4ull*count>pos || pos>length)
            throw std::runtime_error("invalid bundle header");
        auto sizes=read_at(f,start+60,4ull*count);
        CC_SHA256_CTX sha;
        CC_SHA256_Init(&sha);
        unsigned sample=limit? std::min(count,limit):count;
        for(unsigned i=0;i<sample;i++) {
            const uint64_t n=le(sizes.data()+i*4,4);
            if(n>length-pos || n>UINT32_MAX) throw std::runtime_error("invalid chunk size");
            const auto bytes=read_at(f,start+pos,n);
            const size_t wanted=std::min<uint64_t>(chunk,total-uint64_t(i)*chunk);
            std::vector<uint8_t> decoded(wanted+64);
            if(Ooz_Decompress(bytes.data(),uint32_t(n),decoded.data(),wanted)!=int(wanted))
                throw std::runtime_error("decode failed");
            CC_SHA256_Update(&sha, decoded.data(), CC_LONG(wanted));
            pos+=n;
        }
        uint8_t digest[CC_SHA256_DIGEST_LENGTH];
        CC_SHA256_Final(digest,&sha);
        printf("%u/%u chunks SHA256=",sample,count);
        for(auto b:digest) printf("%02x",b);
        puts("");
        return 0;
    } catch(const std::exception& e) {
        fprintf(stderr,"%s\n",e.what());
        return 1;
    }
}
