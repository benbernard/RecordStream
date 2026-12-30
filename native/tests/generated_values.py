"""Seeded mixed-value and command generator shared by CLI differentials and fuzzing."""
import json
import random


def cases(seed=1349, count=128):
    rng = random.Random(seed)
    scalars = [str(i + offset) for i in (0, 2**31, 2**53, 2**63, 2**64, 10**30)
               for offset in (-1, 0, 1)]
    scalars += [str(-(2**63)+d) for d in (-1,0,1)]
    scalars += ['-0', '-0.0', '0.0', 'false', 'true', 'null', None]
    for _ in range(count):
        sign = rng.choice(['', '-'])
        digits = str(rng.randrange(1,10**15))
        exponent = rng.randrange(-40,40)
        scalars.append(f'{sign}{digits[0]}.{digits[1:]}e{exponent:+d}')
    scalars += list(map(json.dumps, ['','0','00','-0','01','2.5','3.0','7',' 123 ','+42','1e2','3foo','abc']))
    # The strings are valid data, but coercing them to infinities or NaN
    # can make a Perl backend print invalid JSON. Test them as text only.
    text_values = scalars + list(map(json.dumps, ['+Inf', '-Inf', 'NaN']))
    def stream(values):
        return ''.join('{"id":%d%s}\n' % (i, (',"x":'+v) if v else '') for i,v in enumerate(values)).encode()
    for cmd,code in [('grep','1'),('grep','{{x}}'),('grep','{{x}} > 0'),
                     ('grep','{{x}} < -1'),('eval','{{x}}'),('eval','{{x}} + 1'),
                     ('xform','{{result}} = {{x}} + 1'),('xform','{{result}} = {{x}} * 2')]:
        yield [cmd,code],stream(text_values if code in ("1", "{{x}}") else scalars)
    refs = [json.dumps(rng.choice([[i], {"k":i},[],{}])) for i in range(count)]
    for code in ('{{x}}', '{{x}} > 0', '{{x}} == {{x}}', '{{x}} eq {{x}}'):
        yield ['grep',code],stream(refs)
    grouped = b''.join((json.dumps({'a':i%4,'b':i%3,'v':i%7,'w':i%9+0.25})+'\n').encode() for i in range(29))
    for op in ('count','ct','dcount,v','cb,v','min,v','max,v','sum,v','avg,v','perc,75,v','percmap,10 50 90,v',
               'var,v','stddev,v','cov,v,w','corr,v,w','linreg,v,w','first,v','last,v','records','firstrec','lastrec',
               'recformin,v','recformax,v','array,v','uarray,v','concat,/,v','uconcat,/,v','vk,v,w','mode,a'):
        yield ['collate','-a',op],grouped
    for flags in (['-k','a,b'],['-k','a,b','--cube'],['-k','a','--adjacent'],['-c','window,3'],
                  ['-c','keylru,a,2'],['-k','a','--incremental'],['-k','a','--no-bucket'],
                  ['-A','p=perc(50,snip(<<{{v}}+{{w}}>>))']):
        yield ['collate',*flags,'-a','count'],grouped
