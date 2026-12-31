#!/usr/bin/env python3
"""Record/check the peer's actual C++ catalog. Never derive it from Rust fixtures."""
from pathlib import Path
import argparse,subprocess,tempfile,os
p=argparse.ArgumentParser(description=__doc__);p.add_argument('runtime',type=Path);p.add_argument('--check',action='store_true');a=p.parse_args()
root=Path(__file__).resolve().parents[2];target=root/'tests/golden/cp437_looks/catalog.txt'
with tempfile.TemporaryDirectory(prefix='cp437-catalog-') as d:
 exe=Path(d)/('catalog.exe' if os.name=='nt' else 'catalog')
 subprocess.run(['c++','-std=c++17','-I'+str(a.runtime.resolve()/'server'),str(Path(__file__).with_suffix('.cpp')),'-o',str(exe)],check=True)
 text=subprocess.check_output([str(exe)],text=True)
 if a.check:
  if target.read_text()!=text:raise SystemExit('stale catalog fixture: regenerate against the real C++ runtime')
 else:target.write_text(text,encoding='utf8',newline='\n')
print('PASS C++ catalog '+('check' if a.check else 'record'))
