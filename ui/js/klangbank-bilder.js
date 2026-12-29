// Tonverläufe der Klangbänke, aus den Aufnahmen gemessen: je Spielart ein Ton aus der Mitte des Umfangs, laute Ebene,
// 1,2 s in 288 Spalten; je Spalte Tal und Spitze als Zeichen in 86 Stufen. `umfang`: tiefste und höchste aufgenommene
// Note (MIDI).
export const BANK_BILDER = Object.freeze({
  geige: {
    gehalten: { umfang: [55, 96],
      bild: 'AbFbDcFcBjBl?m?p:l4j5i9o8q9k9j;i8j1v1v5z3}0|2t0q0w7w8z6x7v8p:n;q:v:v>r8l6k:i=o=l;d<h>k=p:r<s8r7s9q:m:f<g@j>l=s=u9w4u4o5o9o8r6u4v3u5q9n3l-n*q-o1j6m5o9r<s=r=r?k8j6k7h8f9h5h6e;e@dBcDcBe?e>g@fDeCeCeBm>s:w9z7x8q6q6p7q4r6q7q7o7o:p:o;o;t>v@wCv@q?g?d=d?g:g6f3d5a<c=b:e<e9h8l7m7m7k7i;h;q7v6z8{3z2s4r7r7u:r7p6o0p0p2v1v-t,t.q1n5m;mAnDn=l:j=l=j;l;k7k2h3g4h7h:f;f=f>i?m;u9y7x9t:p9q6r1r2s7s4s3p5m3m2p2p7p7p8n:l<i<jBjCk=j;h?e;e8e;f9d4i4k5m5k7i8i;k<k@i>g9p7u7z;{=v9u9v4v1r2s5q3q5p8o4o4r5t9r=o?o>oAk>j<g8i6i:i:h7i6g8c;d=g<k9j9h7k9k9h7i9i<g>dBjAm@r?w=w:r:i;j5q2w2x4y1u1u2r5t6u8z;}9~8z;v8n:g>h?m' },
    tremolo: { umfang: [55, 96],
      bild: 'HgGbFdD^F`D]C_Aa@b@e>h:i6l5l4n4n3q3q5s6s8t9s9s;s:q:q:q9r9r9r:r:r;r<q=p<o;n;l9k8j6h5g4g4f3e3d3e7e<b?dBk>m@o@o?qBs?q?p@n@l?l>l>m?mAj?eDdEcDcBeAcBdDfCf?e<d:b:b:c=d?c?dA`C^G[B`C`@aBeFjAlBlAiBgAeBeAe@eCbFdFdGeEhAb>a8c9f;h=l?j9h<g@e?dBd@h=iBe>e@nBk>m=m>n=o;n7q4o4i3i6f9g=f@fBcChCi;h6m8o8o9p;p9m9o9n9m;i>i9k:w;l4n4p7o;j6h8l:n:k:k8l8l9p9s;q:l=l:j?gCeDbC^@a=j;k8p5q5q5p3n4o5o8o;q>r@i>g:k7r5p7q9q;n8l6h<j9j8l6j;i:i:gBcFaE_Ae<j7j7o=p?o@nBnAqApAp@nEgBbAd:q=l>o?s:m:t8s9p8o8p6s:s=u>rBlClDhGdFaFbDeBgAe>i<k>lAkAk?l:n9p8o7o>pBnBjDd=iCh@j<l;l8p6r5x4y1{.~+~,},y.v4r6l=gCgBd<h;i=i=j=i?hBeDcG`G_' },
    spiccato: { umfang: [55, 96],
      bild: '?f?u>s,~5j5w1n0n5o7n:l9l:j<i@f?h>g@dDfBfBeCdDbFcGbGaGaF`F_F^F^F^F^G[H]I[JZJXJXKWKWLWMWMWMXMXNYMXMYMXMXMWMWMWMWMWMWNVNVNVNVOVOVOVOVPVPVPVPUPUPUPUPTQTQTQTQTQSQSQSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR' },
    pizzicato: { umfang: [55, 93],
      bild: ',u+v,~,}5r>kEiFgHeHbJ`MZOXOVNXNXNYMXNYMXLXLXMWOVPVQTQTQTQTQTRSRSRSRSRSRTRTRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR' },
  },
  streicher: {
    gehalten: { umfang: [28, 94],
      bild: 'G_?`GkE`I^CbFbFfGdBdChEaFdEgCeDe>fBg<h=j;j>l>mDlGiEfEhDhDh@jDfDdCdCcBeBgDgBf;f9d:f=g<i9i6f7g=h8l5k6l9j<e?b?gAcBb?`@a:a8g7h8j9j;i<h>e?e<d:f9g=g=j?h@kBlAj>h=f>d>d@b?`>a?dDeCfDhFdCdAc>b>d?dDfGfGeGgGjElDoBo@o@nAm>i>g=h9g8h6i6h6h6i4m1o0n1n5n5l7j7g9c:a9a:`B`Bc@dAf?f?h@kBmCmDmDnClDhGbGbEaE`D`C_B`Bd@f@h?g=g<i<k=m=n=n<m<k<j9i6g5g5g6i9j;j;i:i:j;l:n>m?l>j=i<e=b@eBgCjAg@jBkCjCjDiCjBk@m<m:k9i9h:i<j;j<m=m=m>j<i<g9f9e9e;g<h>g>g>e>d>d>c@eAhBjDlCkEhFfBhCkAn>p<p;o:o9o8m3n2m3k7m9n=o?oAn@l>eAeCeCfDhFiCkBlAlBkBkAl?k=k;j:i9h6h6e5b4b4c4b6e5g5j3l4m9o9o9p:v;y<}<~;~=|A|AxAtBnFjFjFgFcE`C_C`Ac=e9f' },
    tremolo: { umfang: [28, 94],
      bild: 'J[H[BZH[G_?jBc=c:d>_>d<d>j@hAm=n;i:h<m>l>g7m<p<l<k9n6n6m3h3f2i6k8l;g3f3f1l.l.l,l-m0k0i1h1i4m5l4m7n9p9n6j4j2m3m4p8t7v9t8q9o9m5m1o1o4p1v,t+s.n0i9h9g8f5g2f3f7d;g>e?d?d>d@dAeCbAaJaJeFgCb@aD_E`?cC`BaD]FaDgBh>m=l:j=c=c?c>`@f?hCe@jAcAbBd@l=nCl?o>h:n?m?h>i?gBg?c@h@gAf=dEaG[I_FbHbG_FaAeCfBfCdBa@iAi=h;o7j:o;m8o<l>r>qCrAv<v?{@s>q?lDeDcF`B`C^?e8h9i9j:n;j7h9l4k2p7s9o<p:l@kDjAk<f=f>c=e8b7e5d4k3k0e4d@f@c@g?iAdCbCcCcEeDfFaGgHfFcCcGbAbCaAf?b=e6f6d3e.i(r/o/k,j0e6fBcGfGbDeA]B`>bBj<f@n8j8o;p5k9n9g7g3i6k6j7p7j>cCbFjGeDk=j9g?dBb@e=dAdBaDb?d9j?kCi<g<bDdDeDjDbCc=c<kChChAiAlCm<o=p:f6g9i@h=n<g>g' },
    spiccato: { umfang: [28, 94],
      bild: 'DeAf4h;eBj>o9w=p3s5m0n4p5r7r6s=z6z9v7}5~<|={5y;{>t?s?w?p?lAlDiDhFfE`F_D`D_E_E^F^G`F`G_H`H_I`I^J[I[KZLZLXMXMXMWMWMVNWOWNWOVPVPVPUPUPUPUPUPUPTPTPUPTPUPUPUPUQUPUQUQUQUQUQUQUQUQUQUQTQTQTQTQTRTRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR' },
    pizzicato: { umfang: [28, 94],
      bild: '@d=d=k:f9i8f8p3k4u5u:s4~5z.q0l6j3k5h8e7h7k9j>fCbG`H`K]L^FbDfDdDaCbEaDaE`G_H]H]I]I]I[H[IYKXLWKXLXJXJXKYLWNWNUNVNWMVMVNUNUOTOUOUOTPTPUQTQTQTQTQTPTQTQTQTQTQTQTQTQTQTQTQTQTQUQUPUPUPUPUPUPUPUOUOUOUOUOUOUOUOUOUOUOUOUOUOUOUOUOUPUPUPUPTPTPTPTPTPTPTPTQTQTQTQTQTQTQSQSQSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR' },
  },
  trompete: {
    gehalten: { umfang: [53, 84],
      bild: 'IeHgGiGjHiGlGmGmGmHnJkJiJjKjJkJkIkHlGlFmFmFmEoBrBsAsCsCsEpEpEqEoDpDpCrCqBtBsCsBtBuBuBuBuAt@u@v@v?x?x?x>x>w>v>v>u>u>u>v?w@u@v?vAv@vAwBvAwBwBxByByCyCzC{C{C|C{CzD{C|C{C{D|C|D{D{C|D{DzDzD{C{DzC{C{C{CyC{CzC|C{B{B{CzB|BzBzB|B{B|A{BzA{A{@}@~@~?}?}?}?}>~>~>|>|?{>}>~>z>|>|>}>|>{>|=z>y=z>y>x>y>z>x=y=x>w=v=w=x=w<w<x<w<x<y<z<z<z<z<{=z={={={=|>|>{=|>|>|>{>z>{?z?z?y?x?v?w@v@v@u@uAvAuAvAvAwByBxBxBzAyAzAzA{AzA{AzAzA|A{@z@|@{?z?z?y>x>x?v>w>v>v>v>v>v>v>v=w=v=u=v=v<u=u<u<u<u<u<u<u<u<u<v<u<u<v<v<u<t<t<u<u<v<u<x<v<u<v=u=u=u=u=u=u=t=v=v=u=w=u=u=u<u=t<t=s<s<u<t;u;u;v:w;w:x;x;w;x;w;x;w;v;v;v<u' },
    vibrato: { umfang: [53, 84],
      bild: 'D^E^8m>d7w2r7n6m4q9s6n3p2k1n0o1p0q0q2n2m4l5l7j8i8i8j8k6m5n5p4r4r4r4t4t4t4t4u4t2v3x3y3y3y4z4y6x5z5z7z7y6{9z9z:|<{={=z={;{;z;z8z8y6y6z6{5|7{7{6z8|7|8}9}:};~;~;~;}=}<}>z=}>{>z>{?z>z>z>z>z={={={;{<|<{<{=}=|={<|=z>{>{={=z<z<y<{;{;{<}<|=|<}<|;}:}9}:|9|9}9}9}9~;}:}<~<}=~<|<{=|;z:v:w9w8u8w8v9t7s7q8r8q:o:n;l<k;k<k;k;k;j:l:m:m8q8s8s8u8w9w:x;x<z<z;{;y<y;w;w;w=t;u:u:w9x9v9x:w<w<x<y<w<x<y<w;x;x:y:x<y;z<y;z9z8y7z8y8x8v:s;q=p=n>j?i>h>h@e@fCbDaD`C`B_B`A`A`A`@`@a@a@b@b?d?d>f=h<j;l:m:p;q<r<s<q;p9o7l8l6k7j5k5l6l5m4p5p4o5m5l7i8i:f=c@bA_C_D_D^C^A_@a?b?d?e?e>e>e?d@b@c?b>d?d>f=h>h>h@i@i<i:i8i' },
    staccato: { umfang: [53, 84],
      bild: 'EbDe@l>n?n?n?mAmAk@n>p:u9x6|6~5z6v6u:t=rCq@p?p?o=t<s;r<t>q@lAj@h@l@j@h@fAeCgDdFdGdGfDfCgChCeCeBdEbDbBdBbBaAaA`A`B_C`G`J_K]MWMYNYMXLWLWMVNWNVNVNVNVNWOWOVOWPVPUPUPTPTPTPTPUQUQUQTQTQTQUQUQUQUQUQUQTQTQTQTQTQTQTQTQTRTRTRTRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR' },
    gedaempft: { umfang: [58, 81],
      bild: 'E_Aa?c?d7d:g2h1h/j/k/j/n.k.m+n)r(r(q)q(r*p)p*q)s)t)t*t*s,q.q0p0q1s1u1v1w1x1x1x3w5u5s5p4o4n4p4q4q4r4s5s5r5s5q4r3r3r3s3s3t3t5u5u6t6t6u6s6r6q6p5o6n6n6m6l5m4m4m4m4l3l3l3l4l4l4l4m4m4m4n4o5o5o6o5p6o6p6o6o6o6n5m5l4m4n3n2o2p1p/r/r.s.s.s/q/p0q/o/o/q/p.r/s/r.t/s.t/r/r/r0r0r1q1p2o2p3n3o4l5l5l5l5k6k6k6k6k5l5l5l5l5l5l5l5l5k5l4l4l4m4m3o4o3o4n2o3o2n2o1p1q1q1q1p1o1p3o3p3o3o3n3n3o2o2p2p2p2p1p1q0q0r0r0r0r1q1o3l5k6j9g>e@iAkBmBmBkBkAhAg@f@f:k6o3s1s0v0w1x2w3v5u6t7t7t8s8s;s<r<r<q:p9o8n7n8m8m8m8m8m8m8m8m7l7k7k5m4o4p3q3r3r2q3r2s2r1r1s1r0t0s0s0u0t1u1u2s3s2s3s3r4r4q5p5q4p4q4p4p5o5p6n6n7m7m7m6l6l' },
    nacht: { umfang: [58, 81],
      bild: 'A`?b5n3u5~5|6{2p1n3n1p0s0r1v1w1t2r2r0q0u/t1t0r0r/s0t1p2p5n3o4m3r5n6t5p6s6o6o7o6n6m7m7o7o5m5o6o7m7l7m9l8l7n9j:l7l7l7p5o4s3v2u0z0y1u3t/s/u,w,t-r.u-s,v*r/u(r*u)r*t(r)u(p,q+r.r2o4n5m3m4m3n3n3n3n3n2p2p1q1s1q1s2o2p4p3q4r3r3o1l2o3p2q2l2m2p3q2q1m2n3p3p2p2o2m3n3o4o3p3o2n2n2o3o2q3q3r2q3m2n4o5q5q3q1s1o1n0r1o0r.v,w-t-s.r1q0s1s/s.r.q.s.u-t*r*y+y*s+w+w)u*z+x*t+w,u,s.o1o3n5p6p6p6q6q5q4n3r2o3r3q2r4q4o4o5m6l6m6n5n5o4n3p3m4m4n4o4j5j5m4i5k4l4k3j4m5n4p4o3o3l3i5k3m2j3k3m3m3n5l3m2k3k3l1l4l1l2m3m2l2l2m2n2p4m4n2n2k4i5j5k3k3i4j2n3o3o3q2p4q3o4q4p3o4n3q3p3o4o5q5q5q6q5p6o7n7m6n5n7m5m4p5r4r2r2p2s0q' },
  },
  posaunen: {
    gehalten: { umfang: [28, 85],
      bild: 'G^EfEhEcFfGfHlFlGbGnGmEkHjDiEhDiDjFjBk@kBmAl?m@p<p<q:r9s@v8p8s8v7u8uAq8w9t9s:sCr:r9x9x8x9w>t9w8z7z8yDz7q8|8}8z9z:p9{:{9}:|F{;s;{;|;~;|;n;x<x<z;{Cz;{;z<z<}?|<q<|<{<z<zEt<|<z<y;zE{<o;{;|;|;{Do;|:};|:}D|;m:|:z:y:y@l:z9z9z9zFz9l8|8~8|8|9k8}8}9{9zFz9z9z9y9{:z9i9y8y9y:yEk:w:v:t;sCu:k:v:u9x:xBl:v:v:w:vAv:k;v:w:u:u?k:u:u:w9wBw9k9x9x8x9v9k9w9w:t:qAp:p:s;p:q<s:m:t:s:s:sCl:r:t9v:uAu:n:u:u:v:x@n:w9w9w9vAw9m9w9w9v9wAk9w9x9x8xDy9k9x9x9z9y;m9z9x8z9yCz9x9z9y9z9{8m8y9z9{8{Dl8|9z8{9|?|8m9z9y9{9{Fm9z9z9z7|@|7o8z7|8{8zEn8z8z9y9xDy9o9x:w:x:wAl:x9z:y:wFw:l9y9x9z9w>m9x9y9x:wFx9o9x9x9w9w:m9x9x' },
    staccato: { umfang: [28, 85],
      bild: 'IdHhEpAr>o=p<u<t;o;uFj;|:~:};|:}?j:|;z<y=sGm?n@mBmCnEnDhEoEoEpEnImFnGoHoHnJkIfIhJgJcKaNZL_M]N[NZPYOUOYPXPWQVQUQVQUQURURTRSRTRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR' },
  },
  hoerner: {
    gehalten: { umfang: [28, 85],
      bild: '?aGb@g>f:j<f?o>p@pAoDlClAjCg@a@eAc@aEa>b;i<n@mAq?r<s;r=r@r@qAo?k>k@i;j9l8p7m<s6v2z/|,~*w4~*~*{+y+`Dv,t,t,s-s1s-s.r-s-s-gCr,s+s+s*h?s*t*t)t)t)s)s)s)s*r+i<q,p-o.p/f;p/o0p1o2o3o<o4p5p5p6o=p6q6q6q6e6q6q5q6q7o8r=s8r8s8s9h=t9s9s9s9h9s>t9s:s:s:s>s:s;s;t<l<s<t<t<t<m;t;t;t<s>s<p<s;s;s=s:p:s:s:t<t9q9t9s9s9s;s9s9t9t9t<t9r9t9t:t:s:o:s:s:s:s=s;k;s:s:t=s:j;t;s<s<s=s<r<s<s;s;s;g:s;s;s:t:n:t;s:t:t:t:h;t:t:u:t:g:t;t:t:t9t9t:t9t9s9s9e9s8t9s8s9o9r8s8s8r8r7d9r7r7r6r6j6r9q6q6q6q6p9p6p6p5p5f4p4p3o3p3p2n7o1p1p1p1b4p1p1o0o1o1o5o2o1o2o1_6n1n1o1n0k/n7n/n/n/n/k6n/n/m/n0f0n1n0n0n0m1o6o1o1o2p2b5p2q' },
    staccato: { umfang: [28, 85],
      bild: ';n1y-z7i@~6}:~;z=w7x:v3t4u1v3e8v5r8q9l=k<k<h9hAh8h8e<i<i:k;k<j=gEh>f?b?a>a@`A`A`C`D_E`J_F^F_F_G^H`G`HbIcJcJYJbJ`H^H[GZG]H]H]HYJ[KZLYOYLYLXLXLWPWLVMWNWNWPVOVPUPUPUPUPUPTPUPUQTQTQTQTQTQSRTRTRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR' },
  },
  gitarre: {
    offen: { umfang: [36, 85],
      bild: '.y/~/}/}/}/|2|4{5z6y8y9x:x<w<v<u=u=t=s>s>r>q?q?p?p?o?o?n?m>m>m>l>l>k>k>j>j>j>i>i>h>h>h>h>h>g>g>g>f>f?f?f?f?f?f?e@e@e@eAeAeAeAeBeBeBdBdCdCdCdDdDcDcDcDcEcEcEcEcFcFcFcGcGcGbGbGbGbHbHbHbHbHbIbIaIaIaIaJaJaJaJaJaJ`J`J`J`J`J`J`J`J`J`J`J_J_J_I_I_I_I_I_I_I^I^I^I^I^I^I^I]I]I]I]I]I]I]I]I]I]I]I]I]I]I[I[J[J[J[J[J[J[J[J[J[J[J[J[J[J[JZJZJZJZJZJZJZJZJZKZKZKZKZKZKZKZKZKZKZKZKYKYKYKYJYJYJYJYJXJXJXJXJXJXJXJXJXJXJXJXJXJXKXKXKXKXKXKXKXKXKXKXKXKXKWLXLXLXLXLXLXLXLXMXMXMXMXMWMWMWMWMWMWMWMWNWNWNWNWNWNWNWNWNWNWNWNWNWNWNWNWNWNWNWNWNWNWNWNWNWNWNWNWNWNWNWNWNWNWNWNWNWNWNWNWNWNWNWOWOWOWOWOWOWOWOVOVOV' },
    hand: { umfang: [36, 67],
      bild: '/~+r:g2f9b?^B^C[FXQZHXJWRWLVMVPUNUOUOTOTPTPSQTQTQSRSQSQSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR' },
    kurz: { umfang: [40, 85],
      bild: '(r-g6g<fBbB`B^A]A[@]?]?^?^A^B^B]A]B^D^B^C_C^D^E^E^E^E^D^E^E^E^E^F]F^F^H^H^H[I[L[MXNWOVOUPUQTRTRTRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSQSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR' },
    tot: { umfang: [40, 60],
      bild: '5eE^(s6i:hBcF[J[MYNXMWOVOVOVPUPUPUPUQTQTQTQTQTQTQTRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRSRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRRR' },
  },
  klavier: {
    klang: { umfang: [22, 104],
      bild: '+j.g,q-k+p,s(p-t/q2o5n4r4q6o3o6l5n9p7m7m8o9j:k:j:f;e;d8c9d7d7f7f6f7f8e9e7d8b8c8a7a9b9c:c<b<b<b=b>a>a?`?a@b@`?`>a>a?`@a@`@a@aA`A`A`A`BaA`B`B`B`C`D^E^E^F]E^E^E^E^E]E^E^D^E^F^F]F^F^F^G]F]F]F]G]G]G]H]I]I]I]I]I]J]J]J]J[J[J]J[J[J[J[J[J[I[J]J]J]J[J[J]K]K]K[K]K]L[L[L[L[L[M[M[M[M[M[M[M]M]M]M]M[M]M]M]M]M]M]M]M[M[M[M[N[N[N[N[NZN[N[M[M[M[N[N[M[N[N[N[N[N[N[NZNZNZNZNZNZNZNZNZNZNZNZNZNZNYNYNZNZNZNYNZNZNYNYNYNYNYNYNYNYNXNYNYNXNYNYNXNXNXNXNXNXNXNXNXNXNXNXNXNXNXOXOXOXNXOWOWOXOXOXOXOXOWOWOWOXOXOWOWOWNWOWOWOWOWOWOWOWOWOWOWOWOWOWOWOWOWOWOWOWOWOWOWOWOWOVOVOWOWOWOVOVOVOVPVPVPVOVOVOVOVOVOVPVPV' },
  },
  orgel: {
    klang: { umfang: [24, 84],
      bild: 'FfBhBhD`CnAnAq@g?nDp>q?t@qAu>v:r8j:r:o:m:m9k<n8p9q9g8q8o8p8n7r<r5q3r1gAt0v/y.k1y/z/z2y2kEy2z2z4fEz5y7v8e:u>t;s=r=lBp>p=o<dCp=p>p=j<p<q=q<q<hCq<q;q;`?q;q;q:m:q;q9q9q8hDq8r9s9a;t9t:v9w8o>w7w7x7dAy6y6x7_7w<v7v8v8o<w9w:x;aAx;x;x:d=x;x;x<w;k;w<v<u<^@u;u;v;k=v<w<v<v;h>v:w:x9i=x9y8y8n8z;{9|9|:h<}:~:~;j=~;}<|;m;|?{;y:x:m@v:u:s:k@r;p;o;p;nBq;r;t;fAu;v:w;l<x;y:y:z9f8{9|7|7h6}8~6~5o5~6~4}3|2j2{4z2y3i3x6y3z4z4z6{5|5|5k6|9}6}6h6}9}6|6|6w={6z5y5m5x9w5v6l6u9s7r7q7l8p7o7n7k7n7n7m7j9l6m6n6m5n9o5o4p4o6p3q3p3q5q2q1r1q0n2p0p0p0m2q1q1r/s/n3s/s/s/n/s8s0r0n0p=o0n0m1m1l7k2k3k5k:k6j7j9i>i9j9i8j' },
  },
  chor: {
    ah: { umfang: [46, 78],
      bild: 'C_FdK`IcG^EbFiDeHaHaG^Ca;e=b<cIeA`J]C_H`F`G_D^C_Dc@dIcHcJ`Bj?fBe=hChBj=l8nBg?d9n:n3l<mAh>mAoBh<k?l@o8n?sBn<n7t4q8t2s9t<m=o4i8hBiGkBk3s9p7m@e>e;lBd=l?j<u;o?dDaBcFcEeCeAjAf?hCe>dCh<h;j;k9f<lBdDj@hDh?g@i>d:m5i9f=h?g@k>l;k6o5o3x1|2~9|7w7z;u;q=s?o=k9i1l:k>j@j?h:f=p>l<eDeAc<fAaAfBg>l:m8i7i4n7s8p6n:m2t2y2y9t9o7m8l=n:m;r9r<o:j9f=f;i9h8j:n9p;mCgCfBaBh9pBi@eD`D`H`DdBf=kAp<s<t4s5s4u4s3t3s9o:j<h9d9a<f=bBc?k<g<h>k7k8f<h=j<f=f<e9i?n;k:m8p7p9m;dAaBfAi?f;m7l8o>g<i7h5i0o.u+r3i<k;g?jBg9l9m5o1s4v8m@k?kBeBgCbEaC`BbFdGdCcFc>d<f0g1d5e9f:dAe@a<g>sCtAr;k:p@r?uDsCpBn<h7n3m6n6pBfI^Dh>m>cAiCnBo;p' },
    oh: { umfang: [46, 78],
      bild: 'HZI[I[KXJ]H_I^G]I]I^H_G[L^KYH]L[FaH[K[E_E^=c5k7k<g6fCj=j@j:i?cFcHhAiCk?e?fAa:aDaAkEeG_G_;`;k>l7mEeH]?iF`G_0n1r4i<gAbEcFb;j;i7e;g<g6p;q<lFf@kBnBs>w?p9f9k;d2j2n2v=mChAd@e8h>i@cH^;b1p2t/q;iEdAi>k<i:eBi:dB`HdCk=q6q8n1p8k:h;m;k<d>gCaEeI^MZF^H]KYJ]B]Cb>j@i?h@k<q=p7w:m;l;i:f;i;m;n<hEeCh<h<n4p7s;r=s?y>w>{>~<x<m:m<m9p8g9i>hBfBeEgGjEgFcDcDbEcGbH`HaGdFfEf@h@bBfCd@cBgFcFgFdEa@d>e7l4p7s5v6r<m=jBn@i@h8k=l;i=j<f?c=c6g9g:h>h?l?eEcDcF^C`B`B_CdCbCd?g@e@eFdCf@j<r7o8l5l7m8m7o<l=k<j@iCe@d;e9i6j6p:p7q9n>mDgGdFdF]C`D`C_?a<c8i7f8g5f4j7k:n;l?fE`F`E`E`EfHiCi@l:h9j8i5l3l2l2m5n4k;hDbFc?eCdBc@d=g<h' },
    oo: { umfang: [46, 78],
      bild: 'JXLYL^H^I_MYH]M[I^B`G[K[H^DZE_E^J_I]GZFcEaE_E[F]D^DbH]J]J^LZD_Dg=c=f;d:aCcEcCbCfAgIaA_Gk@c=b=b8_<`?_BcAbAh9e<h=m;s>m@g@dAi;a;e?b@aIZFbB_=hBh>jGbBh>uBh@hAhCmAlAmAfA`@bFj=lAq9m9j?i?l7j<h>v?x=vCsEhFk@b@e<b8g3g2l2rElCmBf>`:h9f<eC`H_?a=`;bC`A_B`?`BaA`I`DeAdEbCeDd@d:m4m8m9q?r9q;p<n>p?lCgGdGh>g>k<lCiDaJ^F_C`BbAeB`D`HdIfHeFfBc@d?fAfBfCcCa;a@fA`@cAaCgBm@k<kAhCfBf<jAl>h=o=h;e>cA[F_Dg?h=d?g=iAl?l=h;k8j:n?m@m=h=i9l;j7j?dAcBcDeEfDeAdB`>a@a?aAd@b?bAb@bAdAbBb?d?g@h@i@kAh?jAp9o4t1w0{.|-|0}4~7z=nBjAfBhCcHeIcEdAc>c;c=e?f>e?dBdCeCdBfCdAcDfFdDgBhCiBhAe@eCbG`HbEcBd@g=a<_=]@aA`A_@`AdAhAh>e;h' },
    ee: { umfang: [46, 78],
      bild: 'BaDcEcIaJ`IdL^I^K^I`G_GaJaG[CeE`BhFfBbD_G]H_D`?g7n7p6s@jBbG[F`G`Ga@d<eB^G]C`Ib@g9q@jCc?a7c5j4m4f<w?l<c5f?h<g?h:gAe@j2j4q0w8~3u8r<u<s<j@o8j@f7v:n;e9l;f5h:i9f3k9m3l5i.m2m2i7k:s7q:t=m?l@s:p>m4j9k>g:e=k?h/j5f7t8l?f6s>l7d8g=k=m;m;p<lDe@f;nBh?g2o6i0o,j6g+k<h<gAh:l9j>g>f;h<n9p7o>m=n?fDr@a>b?eCq@hCd@e7i<hAbAi@e:m:z6q4}9y8z;q.g2i=mCm>m6n6~<x=y:r<p2s8w>s;j5v8o9r9o;w7p=r:nCqCe=qCk8hEc@a8a>l7n9p5s3r8u7p7wBl?kFe=b8d@f=g2k4f3m7l0m,o+k4h3j9f:l9gBc@iAeDi>i?h@r@d:j=n<n=i8g4n9m>m<l>o<m@i:q2o6p5u6l3q6m8n6t:r;l5m2i<h>g5j7f<e9h=k9s=j;o7l9d8h>j:n;d9q:l8t6p.n7jBk7i2l5h:p:g6g4n<jAj@oDdAkA`GfAg' },
    eh: { umfang: [46, 78],
      bild: 'L^IaIaHcEaFaGaGaI`JaJ^I^EaEbFf?dEbD`DaE]H]J]J^K^I^@f?eBg;j:l;oArCj6d6f6f?e<j=nBqEkBhBj;j?j9k:pCj<d>i@gCj;q=q7r2s.q6w8o=m9k?kEiJcG_H^E^EdDbDf?m>kEcEbC_C^FbCg;e4e6i<i?g;qBj?n=q<m?k:i9i<r?v?p?nBn@uDzDwCmCjAk@gEhDgFkAe:kBd>h?eBq?p9o=r>s;rCrCnFjEi?mAkAkDn<tAo;r=v?m?m;n=k6l=fBbE_FaF_AdDdCe:b=_?`?a>d?fChBj=k?m@p>n=mBk<j9m4s/t/t0k=k=g;hCgFdHgCh@qBlBq=o6n9m4r2w6z2q4k4q8l;f?d;k:g@gCaBbD^FaEaFaEa@a?`=a>a>d;j8k6p8h4j;j:fBbEdCfDe>k:r>r:q7n5r4q3t9e7g;q>h;g;j?i@d?g=iBiCe?`@bAbFgGjGhHiCg?cBdBbAe@hCdDh@d;i9k8h=gAfBjEi?g:g;g=k9g:h=d=h>h?aCaAcFbEfBdBh?h@h<n9n=p>k:m:m:iB`Bd>g7e5j4e4i.g+j(k' },
  },
});

/** Tal und Spitze je Spalte, −1 bis 1. */
export function bankVerlauf(wort) {
  const wert = (i) => { const c = wort.charCodeAt(i) - 40; return (c - (c > 52 ? 1 : 0) - 42.5) / 42.5; };
  return Array.from({ length: wort.length >> 1 }, (_, i) => [wert(2 * i), wert(2 * i + 1)]);
}

/** Derselbe Verlauf in höchstens `spalten` Spalten: Tal und Spitze bleiben, nichts wird gemittelt. */
export function raffe(verlauf, spalten) {
  const n = Math.max(1, Math.min(verlauf.length, Math.floor(spalten)));
  return Array.from({ length: n }, (_, i) => {
    const teil = verlauf.slice(Math.floor(i * verlauf.length / n), Math.max(Math.floor(i * verlauf.length / n) + 1, Math.floor((i + 1) * verlauf.length / n)));
    return [Math.min(...teil.map((p) => p[0])), Math.max(...teil.map((p) => p[1]))];
  });
}
