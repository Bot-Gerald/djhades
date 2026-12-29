// Klangfarben der Klangbänke, aus den Aufnahmen gemessen: je Spielart für einen Ton aus der Mitte des Umfangs (`ton`,
// MIDI), wie laut ein Oberton an jeder Stelle ist, leise und laut gespielt: 64 Punkte von 40 Hz bis 16 kHz
// (logarithmisch), je Punkt ein Zeichen, dB unter der Spitze.
export const BANK_FARBEN = Object.freeze({
  geige: {
    gehalten: { ton: 76, paar: ['eeeeeeeeeeeeeeeeeeeeeeebUROJF((JQNNP009Q0002225698==EGLOPPQU[_be',
      'eeeeeeeeeeeeeeeeeeeeeeee]UROH((JRQQR117T111000./42669<BCFHIJLNQT'] },
    tremolo: { ton: 76, paar: ['eeeeeeeeeeeeeeeeeeeeeed_ZUNI8((:IGFE--4L000///01//:78=CEFIKLQRUY',
      'eeeeeeeeeeeeeeeeeeeeeebYTNHD7((<D@@@--3E///...12//9769BCEHIKNOSW'] },
    spiccato: { ton: 76, paar: ['eeeeeeeeeeeeeeeeeeeeeecWWSMJ;((ANI=:++9H...66689::AACEKNQTVXZ[[]',
      'eeeeeeeeeeeeeeeeeeeeeee_]XTO=((EKJJF++8M000999<<==CCHLORUXY_bdee'] },
    pizzicato: { ton: 74, paar: ['eeeeeeeeeeeeeeeeeeee]WRI@>=.((>RUTJ//LW<<<HHCE=>?PQKKQXYZZZZZZZZ',
      'eeeeeeeeeeeeeeeeeeee_NMLFB@-((6CLG?++@H667===@?EDGMMSW]`ceeeeeee'] },
  },
  streicher: {
    gehalten: { ton: 61, paar: ['eeeeeeeeeeeeeebZUPM5((GLKIE**?I...00011:799;>@BCEGJMPRV[_beeeeee',
      'eeeeeeeeeeeeec_[WQM3((APPNF++5P--.0003253557:;=>?@CFHJNQTVY]_ade'] },
    tremolo: { ton: 61, paar: ['eeeeeeeeeeeeebXSMF:,)*8A?>7((1>,,-...102035578:>@ACFILPSWZ]_acee',
      'eeeeeeeeeeeee]UOLG@0((9??>:((0?--.///005244568:=?@BDGILORUWZ[^`b'] },
    spiccato: { ton: 61, paar: ['eeeeeeeeeeeeee[YODB.((BGFFE++2I00043366::A??@AEHJKNPSWZ^adeeeeee',
      'eeeeeeeeeeeeedZYPHF.((AGFFF**9J///33376:8;<??BEGHILORVZ^`ceeeeee'] },
    pizzicato: { ton: 61, paar: ['eeeeeeeeeeecZSNKB>9.((6?@BA00<F;;;@@@DDIGKKNPQTTUWY[[]`bcdeeeeee',
      'eeeeeeeeeeee]UMHCA=/((8ADCB11;I::;<<<A@DDJJMQSUZ[^adeeeeeeeeeeee'] },
  },
  trompete: {
    gehalten: { ton: 68, paar: ['eeeeeeeeeeeeeeeeee_ZXQPP((DPIII---G333999@AGGMMTTWW^`abdeeeeeeee',
      'eeeeeeeeeeeeeeeeeeeed]ZU((GRRQO(((J***----.2044;<>>AFHKOQTWZ^bee'] },
    vibrato: { ton: 68, paar: ['eeeeeeeeeeeeeeeeee`]XUSQ((FQQQO,,,K...0//3398=<BEHHNUW[acdeeeeee',
      'eeeeeeeeeeeeeeeeeec`[YXR++JUUUQ(((L)))*)),,+*1/0266:=>?CDILPSW[`'] },
    staccato: { ton: 68, paar: ['eeeeeeeeeeeeeeedYVSKFDD<((8DFGD**+B*))/..--1055:?BCGMQSWY]^_abcc',
      'eeeeeeeeeeeeeeeec`[TOMKE))9JLLG**+C)((+**,,.,1/37778>BBEGHIMPTX['] },
    gedaempft: { ton: 70, paar: ['eeeeeeeeeeeeeeeeeea[UTROK../LMNM+++GD**A((()+,438<<ACEMTX]_abcee',
      'eeeeeeeeeeeeeeeeeeeed`]ZX334YZYX...QM++J++((*++),102349<<=@DKNRT'] },
    nacht: { ton: 70, paar: ['eeeeeeeeeeeeeeeeeeea[WUSQ(()QRTU333TT33K++,,..88;=;?@IJLLPUUWWYZ',
      'eeeeeeeeeeeeeeeeeeeeeb]YW++-UWY[444SX44L**()((.,,.,..0144654689;'] },
  },
  posaunen: {
    gehalten: { ton: 56, paar: ['eeeeeeeeeeec[XWV7++OTTTN((FJ)))---2165;>?GLOQTVZ^`beeeeeeeeeeeee',
      'eeeeeeeeeeeeeeea@77VYYUP--JJ)))(((+*1/03369:<?ACGKKOSUZ^beeeeeee'] },
    staccato: { ton: 56, paar: ['eeeeeeeeeeeea]VR5++IPQPJ((BI+++---33A>?DEJNOPTWZ_beeeeeeeeeeeeee',
      'eeeeeeeeeeeed`YT722KRROH--?G)))((())/+,00155467;<>@ACDEGJLMMOPQS'] },
  },
  hoerner: {
    gehalten: { ton: 56, paar: ['eeeeeeeeeeeeeebW6))IPXVM((DK***111<;DDQ]]eeeeeeeeeeeeeeeeeeeeeee',
      'eeeeeeeeeeeeeeeZ6..PXXWF((GP+++22265:9<?>BEINPPSX^aeeeeeeeeeeeee'] },
    staccato: { ton: 56, paar: ['eeeeeeeeeeeec]PD5**:GJKB((3F--.445?>ECHNTVZadedeeeeeeeeeeeeeeeee',
      'eeeeeeeeeeeeeeZP4..>PQPF((/H(()///75:9<?@BEJJKNRUY]`eeeeeeeeeeee'] },
  },
  gitarre: {
    offen: { ton: 60, paar: ['eeeeeeeeeeeeeeeedaZ((,ee^^***dP..b11556665:==BEMUYXZ`beeeeeeeeee',
      'eeeeeeeeeeeeeeeeed_,,/ceee)))eF))[((./,+,*,2168>FNNPVX]eeeeeeeee'] },
    hand: { ton: 52, paar: ['eeeeeeeeed`ZP@((*FV^Y2//QP==YII[[]eeeeeeeeeeeeeeeeeeeeeeeeeeeeee',
      'eeeeeeeecb`YP>((*ESXT-++MC00K88KLGINQY[_eeeeeeeeeeeeeeeeeeeeeeee'] },
    kurz: { ton: 62, paar: ['eeeeee`^^]]a`URPPLG;(()5GHE-))??00E99??>@821259@BBCCBCJUUWY[^bbd',
      'eeeeee`^^]]a`URPPLG;(()5GHE-))??00E99??>@821259@BBCCBCJUUWY[^bbd'] },
    tot: { ton: 50, paar: ['XWVTSPNLA<;@BH:547,((<99.((;FIK<<)*9LLMRRRRSSTSSSSSTTTUUVVWXXYZ]',
      'XWVTSPNLA<;@BH:547,((<99.((;FIK<<)*9LLMRRRRSSTSSSSSTTTUUVVWXXYZ]'] },
  },
  klavier: {
    klang: { ton: 63, paar: ['eeeec^SQKKMMIGGKLNMKF((IPSTU222Z;;;>>>HIJHKLddcceeeeeeeeeeeeeeee',
      'eeea_^ROPUXXTSSVVUTRN((JTW[Z001a55533389:9@?EEDEFIILSUUVV`deeeee'] },
  },
  orgel: {
    klang: { ton: 54, paar: ['eeeeeeeeeeedc^P)((IV^]I//NU//FJLJG?@ANOP]]ZZeeeeeeeeeeeeeeeeeeee',
      'eeeeeeeeeeeed`R+**JUKKD((FI//F--88233344>;99@<=HL??XNNZ`UUWeeeee'] },
  },
});

const PUNKTE = 64, HZ_VON = 40, OKTAVEN = Math.log2(16000 / HZ_VON);
const lies = (wort, i) => { const c = wort.charCodeAt(i) - 40; return -(c - (c > 52 ? 1 : 0)); };

/** Die Klangfarbe in dB an `hz`: `paar` leise und laut, `kraft` 0..1 dazwischen. Außerhalb der Messung fällt sie ab. */
export function bankFarbeDb(paar, hz, kraft) {
  const x = Math.log2(Math.max(1, hz) / HZ_VON) / OKTAVEN * (PUNKTE - 1), drin = Math.min(PUNKTE - 1, Math.max(0, x));
  const a = Math.min(PUNKTE - 2, Math.floor(drin)), t = drin - a;
  const eine = (wort) => lies(wort, a) * (1 - t) + lies(wort, a + 1) * t;
  const leise = eine(paar[0]);
  return leise + (eine(paar[1]) - leise) * Math.min(1, Math.max(0, kraft)) - 5 * Math.abs(x - drin);
}
